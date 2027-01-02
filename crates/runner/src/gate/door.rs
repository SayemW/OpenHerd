//! Where the gate takes the box's connections: a port, as a container's, or a socket (a file),
//! where the box has no network to reach a port by.

use std::io;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;

/// A connection from the box, whatever it came by.
pub(crate) trait Conn: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Conn for T {}

/// Where the gate listens.
#[derive(Debug)]
pub(crate) enum Door {
    /// A port.
    Port(TcpListener),
    /// A socket.
    #[cfg(unix)]
    Socket(tokio::net::UnixListener),
}

impl From<TcpListener> for Door {
    fn from(port: TcpListener) -> Self {
        Self::Port(port)
    }
}

impl Door {
    /// Listens at `at`: an address, or `unix:` and a socket's path, whose folder is made.
    pub(crate) async fn open(at: &str) -> io::Result<Self> {
        #[cfg(unix)]
        if let Some(socket) = at.strip_prefix("unix:").map(std::path::Path::new) {
            if let Some(dir) = socket.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // One that an earlier gate left would be in the way.
            let _ = std::fs::remove_file(socket);
            return Ok(Self::Socket(tokio::net::UnixListener::bind(socket)?));
        }
        Ok(Self::Port(TcpListener::bind(at).await?))
    }

    /// The next connection.
    pub(crate) async fn accept(&self) -> io::Result<Box<dyn Conn>> {
        match self {
            Self::Port(port) => {
                let (conn, _) = port.accept().await?;
                let _ = conn.set_nodelay(true);
                Ok(Box::new(conn))
            }
            #[cfg(unix)]
            Self::Socket(socket) => Ok(Box::new(socket.accept().await?.0)),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn it_takes_connections_at_a_socket_also_where_an_earlier_gate_left_one() {
        let dir = std::env::temp_dir().join(format!("openherd-door-{}", std::process::id()));
        let socket = dir.join("made").join("gate.sock");
        let at = format!("unix:{}", socket.display());
        for word in [b"one", b"two"] {
            let door = Door::open(&at).await.unwrap();
            let mut here = tokio::net::UnixStream::connect(&socket).await.unwrap();
            here.write_all(word).await.unwrap();
            let mut got = [0; 3];
            let mut conn = door.accept().await.unwrap();
            conn.read_exact(&mut got).await.unwrap();
            assert_eq!(&got, word);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
