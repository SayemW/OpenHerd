//! `openherd port`: a port in the box, on this computer's 127.0.0.1, while the command runs. The
//! box publishes no port: each connection here goes into the box through a `docker exec` of its
//! own, where `openherd box relay` connects to the port on the box's `localhost`.

use std::future::Future;
use std::process::Stdio;

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;

use crate::fail::stop;
use crate::run::BOX;
use crate::sandbox::{BOX_BIN, running};

/// Serves the box's `port` at `http://127.0.0.1:LOCAL` on this computer (`local`, or the same
/// port), until the program is stopped.
pub(crate) fn port(port: u16, local: Option<u16>) -> anyhow::Result<()> {
    if !running(BOX) {
        return Err(stop!(
            "The box isn't running: `openherd open NAME` starts it, with that agent."
        ));
    }
    crate::sandbox::current_helpers()?;
    let local = local.unwrap_or(port);
    on_runtime(async move {
        let listener = TcpListener::bind(("127.0.0.1", local)).await.map_err(|e| {
            stop!(
                "Port {local} on this computer: {e}. `openherd port {port} --local OTHER` serves \
                 it at another port here."
            )
        })?;
        crate::ui::say(&format!(
            "The box's port {port} is at http://127.0.0.1:{local} on this computer, until Ctrl-C."
        ));
        serve(listener, relay_command(BOX, port)).await;
        Ok(())
    })
}

/// In the box: connects to `port` on its `localhost` and carries this program's input there and
/// what comes back to its output, until the port's side closes.
pub(crate) fn relay(port: u16) -> anyhow::Result<()> {
    on_runtime(async move {
        let conn = TcpStream::connect(("localhost", port))
            .await
            .map_err(|e| stop!("Nothing answers on the box's port {port}: {e}."))?;
        let (from_port, to_port) = conn.into_split();
        both_ways(tokio::io::stdin(), to_port, from_port, tokio::io::stdout()).await?;
        Ok(())
    })
}

/// Runs `work` to its end, on a runtime of its own. Nothing waits for what's still reading this
/// program's input then: the relay's input can stay open after the port's side closed.
fn on_runtime<T>(work: impl Future<Output = anyhow::Result<T>>) -> anyhow::Result<T> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let done = runtime.block_on(work);
    runtime.shutdown_background();
    done
}

/// The command that carries one connection into a container of the box's image, to `port` there.
fn relay_command(container: &str, port: u16) -> Vec<String> {
    let port = port.to_string();
    crate::engine::command(&[
        "docker", "exec", "-i", "-u", "agent", container, BOX_BIN, "box", "relay", &port,
    ])
}

/// A port on this computer that's carried into a container, until this is dropped.
pub(crate) struct Carried(Option<tokio::runtime::Runtime>);

impl Drop for Carried {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// Carries port `here` on this computer's 127.0.0.1 to `port` in a container of the box's image,
/// meanwhile.
pub(crate) fn carry(here: u16, container: &str, port: u16) -> std::io::Result<Carried> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let listener = runtime.block_on(TcpListener::bind(("127.0.0.1", here)))?;
    runtime.spawn(serve(listener, relay_command(container, port)));
    Ok(Carried(Some(runtime)))
}

/// Takes connections for as long as the listener stands: each goes both ways through a run of
/// `cmd`, its input and output.
async fn serve(listener: TcpListener, cmd: Vec<String>) {
    loop {
        let Ok((conn, _)) = listener.accept().await else {
            continue;
        };
        let cmd = cmd.clone();
        tokio::spawn(async move {
            let _ = pipe(conn, &cmd).await;
        });
    }
}

/// Carries `conn` into `cmd`'s input and its output back, until its output ends; then it stops.
async fn pipe(conn: TcpStream, cmd: &[String]) -> std::io::Result<()> {
    let Some((program, args)) = cmd.split_first() else {
        return Ok(());
    };
    let mut cmd = Command::new(program);
    crate::run::no_window(cmd.as_std_mut());
    let mut child = cmd
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Ok(());
    };
    let (from_conn, to_conn) = conn.into_split();
    both_ways(from_conn, input, output, to_conn).await
}

/// Carries `here_in` to `there_in` and `there_out` back to `here_out`, each piece as it comes,
/// until `there_out` ends: the far side closed, and what's still coming from here goes nowhere.
/// The end of `here_in` closes `there_in`, so the far side sees the end of what was sent.
async fn both_ways(
    mut here_in: impl AsyncRead + Unpin + Send + 'static,
    mut there_in: impl AsyncWrite + Unpin + Send + 'static,
    mut there_out: impl AsyncRead + Unpin,
    mut here_out: impl AsyncWrite + Unpin,
) -> std::io::Result<()> {
    let up = tokio::spawn(async move {
        let _ = tokio::io::copy(&mut here_in, &mut there_in).await;
        let _ = there_in.shutdown().await;
    });
    let back = tokio::io::copy(&mut there_out, &mut here_out).await;
    let _ = here_out.shutdown().await;
    up.abort();
    back.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use tokio::io::AsyncReadExt;

    /// A server on this computer that reads what it's sent until its end, answers `got: ` and that,
    /// and closes: its address.
    async fn answering() -> std::net::SocketAddr {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut conn, _) = server.accept().await.unwrap();
            let mut got = Vec::new();
            conn.read_to_end(&mut got).await.unwrap();
            conn.write_all(b"got: ").await.unwrap();
            conn.write_all(&got).await.unwrap();
        });
        addr
    }

    #[tokio::test]
    async fn the_relay_sends_its_input_and_brings_back_the_answer() {
        let (from_port, to_port) = TcpStream::connect(answering().await)
            .await
            .unwrap()
            .into_split();
        let input = Cursor::new(b"GET / HTTP/1.0\r\n\r\n".to_vec());
        let mut out = Vec::new();
        both_ways(input, to_port, from_port, &mut out)
            .await
            .unwrap();
        assert_eq!(out, b"got: GET / HTTP/1.0\r\n\r\n");
    }

    #[test]
    fn the_relay_says_when_nothing_answers() {
        let free = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let err = relay(free).unwrap_err().to_string();
        assert!(err.contains(&format!("port {free}")), "{err}");
    }

    #[test]
    fn a_connection_goes_into_the_box_by_docker_exec() {
        assert_eq!(
            relay_command(BOX, 3000),
            [
                "docker",
                "exec",
                "-i",
                "-u",
                "agent",
                "openherd-box",
                "/usr/local/bin/openherd",
                "box",
                "relay",
                "3000"
            ]
        );
    }

    /// Each connection here runs the command, which here says back what it's sent (`cat`, where
    /// the real one is the relay in the box), and its answer comes back.
    #[cfg(unix)]
    #[tokio::test]
    async fn each_connection_goes_through_the_command_both_ways() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(serve(listener, vec!["cat".to_string()]));
        for text in ["one", "two"] {
            let mut conn = TcpStream::connect(addr).await.unwrap();
            conn.write_all(text.as_bytes()).await.unwrap();
            conn.shutdown().await.unwrap();
            let mut back = String::new();
            conn.read_to_string(&mut back).await.unwrap();
            assert_eq!(back, text);
        }
    }
}
