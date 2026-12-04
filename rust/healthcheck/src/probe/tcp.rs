use super::{Context, Failure, Outcome, within};
use crate::net::{self, Proto};
use serde::Deserialize;
use std::fmt;
use std::io;
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

pub const LOCALHOST: &str = "127.0.0.1";

/// A TCP port that accepts a connection.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tcp {
    #[serde(default = "localhost")]
    pub host: String,
    pub port: u16,
}

pub fn localhost() -> String {
    LOCALHOST.to_string()
}

impl Tcp {
    pub fn validate(&self) -> Result<(), String> {
        validate(&self.host, self.port)
    }

    pub fn run(&self, ctx: &Context) -> Outcome {
        connect(&self.host, self.port, ctx).map(drop)
    }
}

pub fn validate(host: &str, port: u16) -> Result<(), String> {
    if !valid_host(host) {
        return Err("host must be a host name or an address".to_string());
    }
    if port == 0 {
        return Err("port must not be 0".to_string());
    }
    Ok(())
}

/// Whether `host` is a name, or an address as it is written alone (no
/// brackets, port or zone), that can be connected to. It is resolved, and
/// for http sent as a header, so it is held to what both will take as the
/// same thing.
fn valid_host(host: &str) -> bool {
    if let Ok(ip) = host.parse::<IpAddr>() {
        // Not an address to connect to: nor is one that only means
        // something on an interface, which there is no way here to name.
        let link_local = matches!(ip, IpAddr::V6(v6) if v6.segments()[0] & 0xffc0 == 0xfe80);
        return !ip.to_canonical().is_unspecified() && !link_local;
    }
    // Labels of letters, digits, hyphens and underscores, as host names
    // are. The last is not a number: `127.1`, `010.0.0.1` and `0x7f.1` are
    // addresses to the resolver, in forms that are not said here, and not
    // the ones they look like.
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    };
    let last = host.rsplit('.').next().unwrap_or_default();
    let hex = last
        .strip_prefix("0x")
        .or_else(|| last.strip_prefix("0X"))
        .is_some_and(|digits| digits.chars().all(|c| c.is_ascii_hexdigit()));
    let numeric = last.chars().all(|c| c.is_ascii_digit()) || hex;
    host.len() <= 253 && host.split('.').all(label) && !numeric
}

/// Connect to `host:port`. Unless remote targets are allowed, the only
/// addresses connected to are ones where something here is listening.
pub fn connect(host: &str, port: u16, ctx: &Context) -> Result<TcpStream, Failure> {
    let mut addrs = resolve(host, port, ctx)?;
    if addrs.is_empty() {
        return Err("resolve: no addresses".into());
    }
    if !ctx.allow_remote {
        addrs = listened_on(addrs, ctx)?;
    }
    connect_any(&addrs, ctx, TcpStream::connect_timeout)
}

/// Connect to the first of `addrs` that will have it. The answer is only
/// known to be no if every one of them refused: one that could not be tried
/// to a conclusion might have accepted.
///
/// Each is given its share of the time that is left, so that one that does
/// not answer cannot use up what the next would need.
fn connect_any<T>(
    addrs: &[SocketAddr],
    ctx: &Context,
    mut connect: impl FnMut(&SocketAddr, Duration) -> io::Result<T>,
) -> Result<T, Failure> {
    let mut refused = None;
    let mut unknown = None;
    for (tried, addr) in addrs.iter().enumerate() {
        let share = ctx.remaining()? / (addrs.len() - tried) as u32;
        match connect(addr, share) {
            Ok(stream) => return Ok(stream),
            // Nothing accepting there.
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                refused = Some(Failure::no(e.to_string()));
            }
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                unknown = Some(Failure::from("timed out"));
            }
            Err(e) => unknown = Some(e.to_string().into()),
        }
    }
    Err(unknown
        .or(refused)
        .unwrap_or_else(|| "no address to connect to".into()))
}

/// Narrow `addrs` to those with a TCP listener here. Every one of them has
/// to be an address of this host to begin with, so that what a name resolves
/// to cannot steer a probe elsewhere.
fn listened_on(addrs: Vec<SocketAddr>, ctx: &Context) -> Result<Vec<SocketAddr>, Failure> {
    within(
        ctx,
        move || -> io::Result<Result<Vec<SocketAddr>, Failure>> {
            let proc = Path::new(net::PROC);
            for addr in &addrs {
                if !net::is_local(proc, addr.ip())? {
                    return Ok(Err(
                        "not an address of this host (allow_remote is off)".into()
                    ));
                }
            }
            let Some(port) = addrs.first().map(SocketAddr::port) else {
                return Ok(Ok(addrs));
            };
            let listeners = net::listeners(Proto::Tcp, port)?;
            let addrs: Vec<SocketAddr> = addrs
                .into_iter()
                .filter(|addr| {
                    listeners
                        .iter()
                        .any(|l| net::covers(l, addr.ip(), addr.port()))
                })
                .collect();
            Ok(if addrs.is_empty() {
                Err(Failure::no("nothing is listening there"))
            } else {
                Ok(addrs)
            })
        },
    )?
    .map_err(|e| format!("cannot tell what is listening here: {e}"))?
}

/// Resolve `host`. A name goes to the system resolver, which has no timeout
/// of its own, so it is bounded by the probe's deadline.
fn resolve(host: &str, port: u16, ctx: &Context) -> Result<Vec<SocketAddr>, String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let name = host.to_string();
    within(ctx, move || {
        (name.as_str(), port)
            .to_socket_addrs()
            .map(|addrs| addrs.collect::<Vec<_>>())
    })
    .map_err(|e| format!("resolve: {e}"))?
    .map_err(|e| format!("resolve: {e}"))
}

impl fmt::Display for Tcp {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "tcp {}:{}", self.host, self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn ctx(allow_remote: bool) -> Context {
        Context::new(allow_remote, Duration::from_secs(2))
    }

    #[test]
    fn connects_to_a_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let probe: Tcp = serde_yaml::from_str(&format!("port: {port}")).unwrap();
        assert_eq!(probe.host, "127.0.0.1");
        assert_eq!(probe.run(&ctx(false)), Ok(()));
        // Held, so that the port cannot pass to another test meanwhile.
        drop(listener);
    }

    #[test]
    fn several_addresses_are_a_no_only_if_every_one_refused() {
        use io::ErrorKind::{ConnectionRefused, HostUnreachable, TimedOut};
        let addrs: Vec<SocketAddr> = (1..=3)
            .map(|n| format!("192.0.2.{n}:80").parse().unwrap())
            .collect();
        let attempt = |results: [Option<io::ErrorKind>; 3]| {
            let mut results = results.into_iter();
            connect_any(&addrs, &ctx(true), |addr, _| {
                match results.next().unwrap() {
                    None => Ok(*addr),
                    Some(kind) => Err(io::Error::from(kind)),
                }
            })
        };
        let refused = Some(ConnectionRefused);
        // The first that accepts will do, whatever came before.
        assert_eq!(attempt([refused, Some(TimedOut), None]), Ok(addrs[2]));
        assert!(attempt([refused, refused, refused]).unwrap_err().known);
        // One that could not be tried leaves it open, wherever it falls.
        for results in [
            [Some(HostUnreachable), refused, refused],
            [refused, Some(TimedOut), refused],
            [refused, refused, Some(HostUnreachable)],
        ] {
            assert!(!attempt(results).unwrap_err().known);
        }
        assert_eq!(attempt([Some(TimedOut); 3]).unwrap_err(), "timed out");
        let none: Result<(), Failure> = connect_any(&[], &ctx(true), |_, _| Ok(()));
        assert!(!none.unwrap_err().known);
    }

    #[test]
    fn an_address_that_does_not_answer_leaves_time_for_the_next() {
        let addrs: Vec<SocketAddr> = (1..=3)
            .map(|n| format!("192.0.2.{n}:80").parse().unwrap())
            .collect();
        // The first takes all the time it is given, and no more than that.
        let total = Duration::from_secs(3);
        let patient = Context::new(true, total);
        let mut shares = Vec::new();
        let connected = connect_any(&addrs, &patient, |addr, share| {
            shares.push(share);
            if *addr == addrs[0] {
                std::thread::sleep(share);
                return Err(io::Error::from(io::ErrorKind::TimedOut));
            }
            Ok(*addr)
        });
        assert_eq!(connected, Ok(addrs[1]));
        // A third of the whole for the first, and for the second half of
        // what that left: about as much again, and nothing like none.
        assert!(shares[0] <= total / 3, "{shares:?}");
        assert!(shares[1] >= total / 6, "{shares:?}");
        assert!(shares[1] <= total / 3, "{shares:?}");
        // With the time gone, the rest are not tried.
        let expired = Context::new(true, Duration::ZERO);
        let late: Result<(), Failure> = connect_any(&addrs, &expired, |_, _| Ok(()));
        assert_eq!(late.unwrap_err(), "timed out");
    }

    #[test]
    fn says_no_only_when_it_could_tell() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // Nothing listens at this address: a definite no.
        let nothing = connect("127.0.0.2", port, &ctx(false)).err().unwrap();
        assert!(nothing.known, "{nothing}");
        // Not allowed to look, and out of time, are not answers.
        let refused = connect("192.0.2.1", port, &ctx(false)).err().unwrap();
        assert!(!refused.known, "{refused}");
        let expired = Context::new(false, Duration::ZERO);
        let late = connect("127.0.0.1", port, &expired).err().unwrap();
        assert!(!late.known, "{late}");
    }

    #[test]
    fn refuses_remote_unless_allowed() {
        // TEST-NET-1: never routed, so nothing is contacted either way.
        let probe: Tcp = serde_yaml::from_str("{host: 192.0.2.1, port: 9}").unwrap();
        let refused = probe.run(&ctx(false)).unwrap_err();
        assert!(refused.contains("not an address of this host"), "{refused}");
        let allowed = probe
            .run(&Context::new(true, Duration::from_millis(50)))
            .unwrap_err();
        assert!(!allowed.contains("this host"), "{allowed}");
    }

    #[test]
    fn connects_only_where_something_is_listening() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // The same port at another loopback address has no listener.
        assert_eq!(
            connect("127.0.0.2", port, &ctx(false)).err().unwrap(),
            "nothing is listening there"
        );
        assert!(connect("127.0.0.1", port, &ctx(false)).is_ok());
        assert!(connect("::ffff:127.0.0.1", port, &ctx(false)).is_ok());
        drop(listener);
    }

    #[test]
    fn connects_to_a_listener_on_every_address() {
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(connect("127.0.0.1", port, &ctx(false)).is_ok());
        for own in net::local_addresses(Path::new(net::PROC)).unwrap() {
            if own.is_ipv4() {
                assert!(
                    connect(&own.to_string(), port, &ctx(false)).is_ok(),
                    "{own}"
                );
            }
        }
    }

    #[test]
    fn expired_deadline_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let expired = Context::new(false, Duration::ZERO);
        assert_eq!(
            connect("127.0.0.1", port, &expired).err().unwrap(),
            "timed out"
        );
    }

    #[test]
    fn resolves_names_and_literals() {
        let any = |host: &str| resolve(host, 80, &ctx(false)).unwrap();
        assert_eq!(any("127.0.0.1"), vec!["127.0.0.1:80".parse().unwrap()]);
        assert_eq!(any("::1"), vec!["[::1]:80".parse().unwrap()]);
        assert!(any("localhost").iter().all(|a| a.ip().is_loopback()));
        let expired = Context::new(false, Duration::ZERO);
        assert_eq!(
            resolve("localhost", 80, &expired).unwrap_err(),
            "resolve: timed out"
        );
    }

    #[test]
    fn validates() {
        assert!(validate("", 1).is_err());
        assert!(validate("a b", 1).is_err());
        assert!(validate("a\r\nX: y", 1).is_err());
        assert!(validate("a/b", 1).is_err());
        assert!(validate("h\u{e9}", 1).is_err());
        assert!(validate(&"a".repeat(254), 1).is_err());
        assert!(validate("::1", 1).is_ok());
        assert!(validate("[::1]", 1).is_err());
        assert!(validate("127.0.0.1:80", 1).is_err());
        assert!(validate("127.0.0.1.", 1).is_err());
        assert!(validate("fe80::1%eth0", 1).is_err());
        assert!(validate("a\0b", 1).is_err());
        assert!(validate(".a", 1).is_err());
        assert!(validate("::ffff:10.0.0.5", 1).is_ok());
        // Not addresses to connect to.
        for host in ["0.0.0.0", "::", "fe80::1", "::ffff:0.0.0.0"] {
            assert!(validate(host, 1).is_err(), "{host}");
        }
        // Addresses to the resolver, and not the ones they look like.
        for host in [
            "127.1",
            "010.0.0.1",
            "2130706433",
            "0x7f.1",
            "1.2.3.4.5",
            "1.2.3",
        ] {
            assert!(validate(host, 1).is_err(), "{host}");
        }
        // Names that only begin as a number in hex does.
        for host in ["0xservice", "api.0xample", "0xg"] {
            assert!(validate(host, 1).is_ok(), "{host}");
        }
        for host in ["0x", "0X7F", "a.0x7f000001"] {
            assert!(validate(host, 1).is_err(), "{host}");
        }
        // Not names.
        let long = "a".repeat(64);
        for host in ["a..b", "a.-b", "a-.b", "-a", long.as_str()] {
            assert!(validate(host, 1).is_err(), "{host}");
        }
        for host in [
            "a",
            "a1",
            "1a",
            "svc.ns.svc.cluster.local",
            "x_y.z-1",
            "127.0.0.1",
            "10.0.0.1",
        ] {
            assert!(validate(host, 1).is_ok(), "{host}");
        }
        assert!(validate("svc-1.example_x", 1).is_ok());
        assert!(validate("localhost", 0).is_err());
        assert!(validate("localhost", 1).is_ok());
    }
}
