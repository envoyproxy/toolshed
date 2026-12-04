use super::Context;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;

/// A connection to a probed target whose reads and writes can be bounded by
/// the time the probe has left.
pub trait Conn: Read + Write {
    /// Bound the next read or write by the time left.
    fn limit(&self, ctx: &Context) -> Result<(), String>;
}

/// A connection with nothing layered over it.
pub enum Plain {
    Tcp(TcpStream),
    Unix(UnixStream),
}

impl Conn for Plain {
    fn limit(&self, ctx: &Context) -> Result<(), String> {
        let left = Some(ctx.remaining()?);
        match self {
            Plain::Tcp(s) => s
                .set_read_timeout(left)
                .and_then(|_| s.set_write_timeout(left)),
            Plain::Unix(s) => s
                .set_read_timeout(left)
                .and_then(|_| s.set_write_timeout(left)),
        }
        .map_err(|e| e.to_string())
    }
}

impl Read for Plain {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Plain::Tcp(s) => s.read(buf),
            Plain::Unix(s) => s.read(buf),
        }
    }
}

impl Write for Plain {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Plain::Tcp(s) => s.write(buf),
            Plain::Unix(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Plain::Tcp(s) => s.flush(),
            Plain::Unix(s) => s.flush(),
        }
    }
}

/// Describe an I/O error without anything the peer sent.
pub fn io_error(e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => "timed out".to_string(),
        // What a TLS layer reports once the handshake is done. Its message
        // can describe what the peer sent.
        io::ErrorKind::InvalidData => "protocol error".to_string(),
        // And what it reports of a peer that leaves without saying so,
        // which it says at length.
        io::ErrorKind::UnexpectedEof => "connection closed unexpectedly".to_string(),
        _ => e.to_string(),
    }
}
