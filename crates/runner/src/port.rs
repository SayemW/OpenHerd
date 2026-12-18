//! `openherd port`: a port in the box, on this computer's 127.0.0.1, while the command runs. The
//! box publishes no port: each connection here goes into the box through a `docker exec` of its
//! own, where `openherd box relay` connects to the port on the box's `localhost`.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::process::{Command, Stdio};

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
    let listener = TcpListener::bind(("127.0.0.1", local)).map_err(|e| {
        stop!(
            "Port {local} on this computer: {e}. `openherd port {port} --local OTHER` serves it at \
             another port here."
        )
    })?;
    crate::ui::say(&format!(
        "The box's port {port} is at http://127.0.0.1:{local} on this computer, until Ctrl-C."
    ));
    serve(&listener, &relay_command(port));
    Ok(())
}

/// The command that carries one connection into the box, to `port` there.
fn relay_command(port: u16) -> Vec<String> {
    let port = port.to_string();
    [
        "docker", "exec", "-i", "-u", "agent", BOX, BOX_BIN, "box", "relay", &port,
    ]
    .map(String::from)
    .to_vec()
}

/// Takes connections for as long as the listener stands: each goes both ways through a run of
/// `cmd`, its input and output, in a thread of its own.
fn serve(listener: &TcpListener, cmd: &[String]) {
    for conn in listener.incoming().flatten() {
        let cmd = cmd.to_vec();
        std::thread::spawn(move || pipe(conn, &cmd));
    }
}

/// Copies `conn` into `cmd`'s input and its output back, until either side ends.
fn pipe(conn: TcpStream, cmd: &[String]) -> std::io::Result<()> {
    let Some((program, args)) = cmd.split_first() else {
        return Ok(());
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let (Some(mut input), Some(mut output)) = (child.stdin.take(), child.stdout.take()) else {
        return Ok(());
    };
    let mut from_conn = conn.try_clone()?;
    let up = std::thread::spawn(move || {
        let _ = copy(&mut from_conn, &mut input);
        // `input` closes here: the far side sees the end of what was sent.
    });
    let mut to_conn = conn;
    let _ = copy(&mut output, &mut to_conn);
    let _ = to_conn.shutdown(Shutdown::Both);
    let _ = child.kill();
    let _ = child.wait();
    let _ = up.join();
    Ok(())
}

/// In the box: connects to `port` on its `localhost` and copies this program's input there and
/// what comes back to its output, until the port's side closes.
pub(crate) fn relay(port: u16) -> anyhow::Result<()> {
    let conn = TcpStream::connect(("localhost", port))
        .map_err(|e| stop!("Nothing answers on the box's port {port}: {e}."))?;
    relay_with(conn, std::io::stdin(), &mut std::io::stdout())
}

/// Copies `input` to `conn` (closing its sending side at the end) and `conn` to `output`, until
/// `conn`'s other side closes.
fn relay_with(
    conn: TcpStream,
    mut input: impl Read + Send + 'static,
    output: &mut impl Write,
) -> anyhow::Result<()> {
    let mut to_port = conn.try_clone()?;
    // Not waited for: once the port's side closes, nothing more goes there.
    std::thread::spawn(move || {
        let _ = copy(&mut input, &mut to_port);
        let _ = to_port.shutdown(Shutdown::Write);
    });
    let mut from_port = conn;
    copy(&mut from_port, output)?;
    Ok(())
}

/// Copies `from` to `to` until `from` ends, sending each piece on at once.
fn copy(from: &mut impl Read, to: &mut impl Write) -> std::io::Result<()> {
    let mut buf = vec![0_u8; 64 * 1024];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        to.write_all(&buf[..n])?;
        to.flush()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A server on this computer that reads what it's sent until its end, answers `got: ` and that,
    /// and closes: its address.
    fn answering() -> std::net::SocketAddr {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut conn, _) = server.accept().unwrap();
            let mut got = Vec::new();
            conn.read_to_end(&mut got).unwrap();
            conn.write_all(b"got: ").unwrap();
            conn.write_all(&got).unwrap();
        });
        addr
    }

    #[test]
    fn the_relay_sends_its_input_and_brings_back_the_answer() {
        let conn = TcpStream::connect(answering()).unwrap();
        let mut out = Vec::new();
        relay_with(
            conn,
            Cursor::new(b"GET / HTTP/1.0\r\n\r\n".to_vec()),
            &mut out,
        )
        .unwrap();
        assert_eq!(out, b"got: GET / HTTP/1.0\r\n\r\n");
    }

    #[test]
    fn the_relay_says_when_nothing_answers() {
        let free = TcpListener::bind("127.0.0.1:0")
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
            relay_command(3000),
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
    #[test]
    fn each_connection_goes_through_the_command_both_ways() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || serve(&listener, &["cat".to_string()]));
        for text in ["one", "two"] {
            let mut conn = TcpStream::connect(addr).unwrap();
            conn.write_all(text.as_bytes()).unwrap();
            conn.shutdown(Shutdown::Write).unwrap();
            let mut back = String::new();
            conn.read_to_string(&mut back).unwrap();
            assert_eq!(back, text);
        }
    }
}
