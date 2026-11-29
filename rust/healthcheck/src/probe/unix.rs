use super::{Context, Failure, Outcome, within};
use serde::Deserialize;
use std::fmt;
use std::io::ErrorKind;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};

/// A unix socket that accepts a connection. A leading `@` names a socket in
/// the abstract namespace.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unix {
    pub path: String,
}

impl Unix {
    pub fn validate(&self) -> Result<(), String> {
        validate(&self.path)
    }

    pub fn run(&self, ctx: &Context) -> Outcome {
        connect(&self.path, ctx).map(drop)
    }
}

pub fn validate(path: &str) -> Result<(), String> {
    if path.is_empty() || path == "@" {
        return Err("unix: path must not be empty".to_string());
    }
    // What fits in a socket address, 108 bytes: a path and the NUL that
    // ends it, or the NUL that begins an abstract name (for which the `@`
    // here stands) and the name.
    if path.len() > if path.starts_with('@') { 108 } else { 107 } || path.contains('\0') {
        return Err(
            "unix: must be at most 107 bytes of path or of abstract name, with no NUL".to_string(),
        );
    }
    if !path.starts_with(['/', '@']) {
        return Err("unix: path must be absolute, or an abstract @name".to_string());
    }
    Ok(())
}

/// Connect to the socket at `path`. Connecting blocks for as long as the
/// listener's backlog is full, so it is bounded by the probe's deadline.
pub fn connect(path: &str, ctx: &Context) -> Result<UnixStream, Failure> {
    let addr = match path.strip_prefix('@') {
        Some(name) => SocketAddr::from_abstract_name(name),
        None => SocketAddr::from_pathname(path),
    }
    .map_err(|e| e.to_string())?;
    within(ctx, move || UnixStream::connect_addr(&addr))?.map_err(|e| match e.kind() {
        // Nothing there, or nothing accepting: the answer is no.
        ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::ConnectionRefused => {
            Failure::no(e.to_string())
        }
        // A socket of another kind, which takes no connections like this.
        _ if e.raw_os_error() == Some(libc::EPROTOTYPE) => Failure::no(e.to_string()),
        _ => e.to_string().into(),
    })
}

impl fmt::Display for Unix {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "unix {}", self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixListener;
    use std::time::Duration;
    use tempfile::TempDir;

    fn ctx() -> Context {
        Context::new(false, Duration::from_secs(2))
    }

    #[test]
    fn connects_to_a_path_socket() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("s.sock");
        let probe = Unix {
            path: path.to_str().unwrap().to_string(),
        };
        assert!(probe.run(&ctx()).is_err());
        let listener = UnixListener::bind(&path).unwrap();
        assert_eq!(probe.run(&ctx()), Ok(()));
        // The socket file outlives its listener, but nothing accepts.
        drop(listener);
        assert!(probe.run(&ctx()).is_err());
    }

    #[test]
    fn connects_to_an_abstract_socket() {
        let name = format!("toolshed-healthcheck-test-{}", std::process::id());
        let probe = Unix {
            path: format!("@{name}"),
        };
        assert!(probe.run(&ctx()).is_err());
        let addr = SocketAddr::from_abstract_name(&name).unwrap();
        let _listener = UnixListener::bind_addr(&addr).unwrap();
        assert_eq!(probe.run(&ctx()), Ok(()));
    }

    #[test]
    fn times_out_when_the_backlog_is_full() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("full.sock");
        let listener = UnixListener::bind(&path).unwrap();
        // Shrink the backlog to a single pending connection, and take it.
        // SAFETY: the descriptor is a listening socket owned by `listener`.
        assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 0) }, 0);
        let _pending = UnixStream::connect(&path).unwrap();

        let probe = Unix {
            path: path.to_str().unwrap().to_string(),
        };
        let short = Context::new(false, Duration::from_millis(100));
        assert_eq!(probe.run(&short), Err("timed out".into()));
    }

    #[test]
    fn says_no_only_when_it_could_tell() {
        let dir = TempDir::new().unwrap();
        let known = |path: &std::path::Path| {
            let probe = Unix {
                path: path.to_str().unwrap().to_string(),
            };
            probe.run(&ctx()).unwrap_err().known
        };
        // Nothing there; nothing accepting; not a socket to connect to.
        assert!(known(&dir.path().join("none.sock")));
        let stale = dir.path().join("stale.sock");
        drop(UnixListener::bind(&stale).unwrap());
        assert!(known(&stale));
        let datagram = dir.path().join("datagram.sock");
        let _socket = std::os::unix::net::UnixDatagram::bind(&datagram).unwrap();
        assert!(known(&datagram));
        std::fs::write(dir.path().join("file"), "x").unwrap();
        assert!(known(&dir.path().join("file/beneath.sock")));
        // Out of time is not an answer.
        let listener = UnixListener::bind(dir.path().join("full.sock")).unwrap();
        // SAFETY: the descriptor is a listening socket owned by `listener`.
        assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 0) }, 0);
        let _pending = UnixStream::connect(dir.path().join("full.sock")).unwrap();
        let probe = Unix {
            path: dir.path().join("full.sock").to_str().unwrap().to_string(),
        };
        let short = Context::new(false, Duration::from_millis(100));
        assert!(!probe.run(&short).unwrap_err().known);
    }

    #[test]
    fn connects_to_the_longest_abstract_name() {
        // Unique to this process in its first bytes, and full length.
        let name = format!(
            "{:<107}",
            format!("toolshed-healthcheck-long-{}", std::process::id())
        );
        assert_eq!(name.len(), 107);
        let probe = Unix {
            path: format!("@{name}"),
        };
        probe.validate().unwrap();
        let addr = SocketAddr::from_abstract_name(&name).unwrap();
        let _listener = UnixListener::bind_addr(&addr).unwrap();
        assert_eq!(probe.run(&ctx()), Ok(()));
    }

    #[test]
    fn validates() {
        assert!(validate("").is_err());
        assert!(validate("@").is_err());
        assert!(validate("/a\0b").is_err());
        assert!(validate("relative.sock").is_err());
        assert!(validate("@abstract").is_ok());
        assert!(validate(&format!("@{}", "a".repeat(107))).is_ok());
        assert!(validate(&format!("@{}", "a".repeat(108))).is_err());
        assert!(validate(&format!("/{}", "a".repeat(107))).is_err());
        assert!(validate(&format!("/{}", "a".repeat(106))).is_ok());
        assert!(validate("/run/x.sock").is_ok());
    }
}
