use super::{Failure, Outcome};
use crate::net::{self, Proto};
use serde::Deserialize;
use std::fmt;
use std::net::IpAddr;

/// Something here is listening: on a TCP or UDP port, optionally at a given
/// address, or on a unix socket.
///
/// This asks the kernel what sockets there are. It connects to nothing and sends
/// nothing, so it also works where a connection says little (UDP) or would
/// disturb the listener. It cannot tell whether the listener responds.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listening {
    /// TCP port.
    pub tcp: Option<u16>,
    /// UDP port.
    pub udp: Option<u16>,
    /// Path of a unix socket, or `@name` for an abstract one.
    pub unix: Option<String>,
    /// Require the port to be reachable at this address: bound to it, or to
    /// every address. A socket bound to `::` counts for an IPv4 address
    /// only if it takes IPv4 too.
    pub address: Option<IpAddr>,
}

impl Listening {
    pub fn validate(&self) -> Result<(), String> {
        match (self.tcp, self.udp, &self.unix) {
            (Some(port), None, None) | (None, Some(port), None) if port != 0 => Ok(()),
            (Some(_), None, None) | (None, Some(_), None) => {
                Err("listening: port must not be 0".to_string())
            }
            (None, None, Some(_)) if self.address.is_some() => {
                Err("listening: unix takes no address".to_string())
            }
            (None, None, Some(path)) => {
                super::unix::validate(path).map_err(|e| format!("listening: {e}"))
            }
            _ => Err("listening: exactly one of tcp, udp, unix is required".to_string()),
        }
    }

    pub fn run(&self) -> Outcome {
        let found = if let Some(path) = &self.unix {
            net::unix_listener(path)
        } else {
            let (proto, port) = match (self.tcp, self.udp) {
                (Some(port), _) => (Proto::Tcp, port),
                (_, port) => (Proto::Udp, port.unwrap_or_default()),
            };
            let listeners = net::listeners(proto, port).map_err(cannot_list)?;
            Ok(self.among(&listeners, port)?)
        };
        match found {
            Ok(true) => Ok(()),
            Ok(false) => Err(Failure::no("not listening")),
            Err(e) => Err(cannot_list(e)),
        }
    }

    /// Whether one of `listeners` is what is asked for. A socket bound to
    /// an interface is listening, but where it can be reached depends on
    /// how what is sent there arrives: asked for at an address, and with
    /// nothing else listening there, it is not known either way.
    fn among(&self, listeners: &[net::Listener], port: u16) -> Result<bool, Failure> {
        let Some(ip) = self.address else {
            return Ok(listeners.iter().any(|l| l.addr.port() == port));
        };
        let mut at = listeners.iter().filter(|l| net::covers(l, ip, port));
        if at.clone().any(|l| l.device == 0) {
            return Ok(true);
        }
        match at.next() {
            Some(_) => Err("a listener there is bound to an interface".into()),
            None => Ok(false),
        }
    }
}

fn cannot_list(e: std::io::Error) -> Failure {
    format!("cannot list sockets: {e}").into()
}

impl fmt::Display for Listening {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some(path) = &self.unix {
            return write!(f, "listening unix {path}");
        }
        let (proto, port) = match (self.tcp, self.udp) {
            (Some(port), _) => ("tcp", port),
            (_, port) => ("udp", port.unwrap_or_default()),
        };
        match self.address {
            Some(IpAddr::V6(ip)) => write!(f, "listening {proto} [{ip}]:{port}"),
            Some(ip) => write!(f, "listening {proto} {ip}:{port}"),
            None => write!(f, "listening {proto} :{port}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, UdpSocket};
    use std::os::unix::net::UnixListener;
    use tempfile::TempDir;

    fn probe(yaml: &str) -> Listening {
        let probe: Listening = serde_yaml::from_str(yaml).unwrap();
        probe.validate().unwrap();
        probe
    }

    #[test]
    fn finds_a_tcp_listener() {
        // Asked about at an address of its own, and while it is held, so
        // that the port passing to another test cannot change the answer.
        let listener = TcpListener::bind("127.0.0.81:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(probe(&format!("tcp: {port}")).run(), Ok(()));
        assert_eq!(
            probe(&format!("{{tcp: {port}, address: 127.0.0.81}}")).run(),
            Ok(())
        );
        // Bound to one address, so not reachable at any other.
        let elsewhere = probe(&format!("{{tcp: {port}, address: 127.0.0.82}}"));
        assert_eq!(elsewhere.run(), Err(Failure::no("not listening")));
        let udp = probe(&format!("{{udp: {port}, address: 127.0.0.81}}"));
        assert_eq!(udp.run(), Err(Failure::no("not listening")));
    }

    #[test]
    fn a_listener_on_every_address_is_at_each_of_them() {
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let yaml = format!("{{tcp: {port}, address: 192.0.2.1}}");
        assert_eq!(probe(&yaml).run(), Ok(()));
    }

    #[test]
    fn an_ipv6_listener_counts_for_ipv4_only_if_it_takes_it() {
        // Not every test environment has IPv6.
        let Ok(listener) = TcpListener::bind("[::]:0") else {
            return;
        };
        let port = listener.local_addr().unwrap().port();
        assert_eq!(probe(&format!("tcp: {port}")).run(), Ok(()));
        assert_eq!(
            probe(&format!("{{tcp: {port}, address: '::'}}")).run(),
            Ok(())
        );
        assert_eq!(
            probe(&format!("{{tcp: {port}, address: '::1'}}")).run(),
            Ok(())
        );
        // std leaves the system default, which is to take both.
        let system = std::fs::read_to_string("/proc/sys/net/ipv6/bindv6only").unwrap();
        let v4 = probe(&format!("{{tcp: {port}, address: 127.0.0.1}}")).run();
        assert_eq!(v4.is_ok(), system.trim() == "0");
    }

    #[test]
    fn finds_a_udp_socket() {
        let socket = UdpSocket::bind("127.0.0.83:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        assert_eq!(
            probe(&format!("{{udp: {port}, address: 127.0.0.83}}")).run(),
            Ok(())
        );
        let tcp = probe(&format!("{{tcp: {port}, address: 127.0.0.83}}"));
        assert_eq!(tcp.run(), Err(Failure::no("not listening")));
    }

    #[test]
    fn finds_a_unix_listener() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("l.sock");
        let yaml = format!("unix: {}", path.display());
        assert_eq!(probe(&yaml).run(), Err(Failure::no("not listening")));
        let _listener = UnixListener::bind(&path).unwrap();
        assert_eq!(probe(&yaml).run(), Ok(()));
    }

    #[test]
    fn a_listener_bound_to_an_interface_is_not_known_to_be_at_an_address() {
        let listener = |addr: &str, device| net::Listener {
            addr: addr.parse().unwrap(),
            dual_stack: false,
            device,
        };
        let asked = probe("{tcp: 80, address: 10.0.0.5}");
        let among = |listeners: &[net::Listener]| asked.among(listeners, 80);
        assert_eq!(among(&[listener("0.0.0.0:80", 0)]), Ok(true));
        assert_eq!(among(&[listener("0.0.0.0:81", 2)]), Ok(false));
        assert_eq!(among(&[]), Ok(false));
        // Bound to an interface: there, but reachable at that address?
        for device in [1, 2] {
            let unsure = among(&[listener("0.0.0.0:80", device)]).unwrap_err();
            assert!(!unsure.known, "{unsure}");
            let unsure = among(&[listener("10.0.0.5:80", device)]).unwrap_err();
            assert!(!unsure.known, "{unsure}");
            // Unless another that is not bound so is there too.
            let both = [listener("0.0.0.0:80", device), listener("10.0.0.5:80", 0)];
            assert_eq!(among(&both), Ok(true));
        }
        // Asked only whether anything is listening on the port, it is.
        assert_eq!(
            probe("tcp: 80").among(&[listener("0.0.0.0:80", 2)], 80),
            Ok(true)
        );
    }

    #[test]
    fn describes_itself() {
        let shown = |yaml: &str| probe(yaml).to_string();
        assert_eq!(shown("tcp: 80"), "listening tcp :80");
        assert_eq!(
            shown("{udp: 53, address: 10.0.0.5}"),
            "listening udp 10.0.0.5:53"
        );
        assert_eq!(shown("{tcp: 80, address: '::1'}"), "listening tcp [::1]:80");
        assert_eq!(shown("unix: '@name'"), "listening unix @name");
    }

    #[test]
    fn validates() {
        let invalid = |yaml: &str| {
            serde_yaml::from_str::<Listening>(yaml)
                .map_err(|e| e.to_string())
                .and_then(|p| p.validate())
                .is_err()
        };
        assert!(invalid("{}"));
        assert!(invalid("{tcp: 80, udp: 80}"));
        assert!(invalid("{tcp: 80, unix: /x}"));
        assert!(invalid("tcp: 0"));
        assert!(invalid("udp: 0"));
        assert!(invalid("unix: ''"));
        assert!(invalid("unix: '@'"));
        assert!(invalid(&format!("unix: /{}", "a".repeat(107))));
        assert!(invalid("{unix: /x, address: 127.0.0.1}"));
        assert!(invalid("{tcp: 80, address: localhost}"));
        assert!(invalid("address: 127.0.0.1"));
        assert!(!invalid("{udp: 53, address: '::'}"));
    }
}
