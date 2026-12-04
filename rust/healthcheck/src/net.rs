//! What this host (or container: the network namespace) is listening on,
//! and which addresses are its own, as the kernel reports them.
//!
//! Sockets are asked for over netlink (`sock_diag(7)`), not read from
//! `/proc/net`: the kernel then lists only the sockets wanted, however many
//! connections there are, and gives every field a length, so that nothing a
//! socket is named can pass for another record.

use std::fs;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;

pub const PROC: &str = "/proc";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Proto {
    Tcp,
    Udp,
}

/// A socket waiting on an address: listening, for TCP, and bound but not
/// connected to a peer, for UDP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub addr: SocketAddr,
    /// Bound to every IPv6 address, and taking IPv4 as well.
    pub dual_stack: bool,
    /// The index of the interface it is bound to (`SO_BINDTODEVICE`), which
    /// is then the only one it takes anything from. Zero if it is not.
    ///
    /// Whether such a socket can be reached at an address depends on how
    /// what is sent there arrives, which is not known here: `covers` goes
    /// by address alone, and what to make of this is left to the caller.
    pub device: u32,
}

/// The sockets waiting for `proto`.
pub fn listeners(proto: Proto, port: u16) -> io::Result<Vec<Listener>> {
    diag::retrying(|| {
        let mut found = Vec::new();
        for family in [libc::AF_INET, libc::AF_INET6] {
            let request = inet::request(family, proto, port);
            match diag::dump(&request, |message| {
                found.extend(inet::parse(message, proto))
            }) {
                Ok(()) => {}
                // A kernel without IPv6 has no such sockets to list.
                Err(e) if family == libc::AF_INET6 && inet::unsupported(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(found)
    })
}

/// Whether a socket bound to `listener` is bound so as to receive what is
/// sent to `ip:port`: to that address, or to every address it takes.
pub fn covers(listener: &Listener, ip: IpAddr, port: u16) -> bool {
    if listener.addr.port() != port {
        return false;
    }
    // An IPv4 address may be held, and asked for, in its IPv6 form.
    let (bound, ip) = (listener.addr.ip().to_canonical(), ip.to_canonical());
    bound == ip
        || match bound {
            IpAddr::V4(any) => any.is_unspecified() && ip.is_ipv4(),
            IpAddr::V6(any) => any.is_unspecified() && (ip.is_ipv6() || listener.dual_stack),
        }
}

/// Whether a unix socket bound to `path` (`@name` if abstract) is waiting:
/// listening, or a datagram socket that has not been given a peer.
pub fn unix_listener(path: &str) -> io::Result<bool> {
    let wanted = match path.strip_prefix('@') {
        Some(name) => unix::Bound::Abstract([b"\0", name.as_bytes()].concat()),
        // A socket keeps the name it was bound with after the path is
        // removed, or taken by another. What is at the path now is what
        // counts, so the socket is identified by its file.
        None => match fs::metadata(path) {
            Ok(file) if file.file_type().is_socket() => unix::Bound::File {
                inode: file.ino() as u32,
                device: filesystem_of(path).unwrap_or_else(|| {
                    unix::kernel_device(libc::major(file.dev()), libc::minor(file.dev()))
                }),
            },
            Ok(_) => return Ok(false),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(false);
            }
            Err(e) => return Err(e),
        },
    };
    diag::retrying(|| {
        let (mut found, mut unsure) = (false, false);
        // Read to the end even once it is found: only the whole answer says
        // whether the answer can be relied on.
        diag::dump(&unix::request(), |message| {
            if let Some(socket) = unix::parse(message) {
                found |= socket.waiting_on(&wanted);
                unsure |= socket.may_be(&wanted);
            }
        })?;
        if !found && unsure {
            return Err(io::Error::other(
                "a socket there could not be told from another",
            ));
        }
        Ok(found)
    })
}

/// The device of the filesystem `path` is on, as the kernel holds it for
/// every file there, and so as it reports it of a socket.
///
/// What a file itself says its device is can be something else: of a btrfs
/// subvolume, for one. The mount the file is reached through says which
/// filesystem that is, and the list of mounts says which device that has.
/// `None` where the kernel is too old to say which mount.
fn filesystem_of(path: &str) -> Option<u32> {
    let cpath = std::ffi::CString::new(path).ok()?;
    // SAFETY: zeroed statx is a valid out-param, and cpath a valid path.
    let mut found: libc::statx = unsafe { std::mem::zeroed() };
    let status = unsafe {
        libc::statx(
            libc::AT_FDCWD,
            cpath.as_ptr(),
            0,
            libc::STATX_MNT_ID,
            &mut found,
        )
    };
    if status != 0 || found.stx_mask & libc::STATX_MNT_ID == 0 {
        return None;
    }
    let mounts = fs::read_to_string(Path::new(PROC).join("self/mountinfo")).ok()?;
    mount_device(&mounts, found.stx_mnt_id)
}

/// The device of the mount `id`, from `mountinfo`:
/// `id parent major:minor root mountpoint ...`.
fn mount_device(mountinfo: &str, id: u64) -> Option<u32> {
    mountinfo.lines().find_map(|line| {
        let mut fields = line.split(' ');
        if fields.next()?.parse::<u64>().ok()? != id {
            return None;
        }
        let (major, minor) = fields.nth(1)?.split_once(':')?;
        Some(unix::kernel_device(
            major.parse().ok()?,
            minor.parse().ok()?,
        ))
    })
}

/// Asking the kernel about sockets, and reading what it says.
mod diag {
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    pub const SOCK_DIAG_BY_FAMILY: u16 = 20;
    /// `struct nlmsghdr`.
    pub const HEADER: usize = 16;

    pub fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
        Some(u16::from_ne_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
    }

    pub fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
        Some(u32::from_ne_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    }

    /// Lengths in netlink are padded to four bytes.
    pub fn aligned(length: usize) -> usize {
        (length + 3) & !3
    }

    fn malformed() -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, "malformed netlink message")
    }

    /// The kernel says when sockets came or went while it was listing them,
    /// which can leave one out. Ask again, a few times.
    pub fn retrying<T>(mut ask: impl FnMut() -> io::Result<T>) -> io::Result<T> {
        let mut attempts = 0;
        loop {
            match ask() {
                Err(e) if e.kind() == io::ErrorKind::Interrupted && attempts < 4 => attempts += 1,
                result => return result,
            }
        }
    }

    /// Send `request` (what follows the netlink header) and hand each
    /// socket in the answer to `each`.
    pub fn dump(request: &[u8], mut each: impl FnMut(&[u8])) -> io::Result<()> {
        let socket = send(request)?;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let length = receive(&socket, &mut buffer)?;
            if parse(&buffer[..length], &mut each)? {
                return Ok(());
            }
        }
    }

    fn send(request: &[u8]) -> io::Result<OwnedFd> {
        // SAFETY: socket has no preconditions.
        let fd = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_RAW | libc::SOCK_CLOEXEC,
                libc::NETLINK_SOCK_DIAG,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd was just opened, and is owned by nothing else.
        let socket = unsafe { OwnedFd::from_raw_fd(fd) };

        let flags = (libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16;
        let mut message = Vec::with_capacity(HEADER + request.len());
        // struct nlmsghdr: length, type, flags, sequence, port.
        message.extend_from_slice(&((HEADER + request.len()) as u32).to_ne_bytes());
        message.extend_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
        message.extend_from_slice(&flags.to_ne_bytes());
        message.extend_from_slice(&[0; 8]);
        message.extend_from_slice(request);
        // SAFETY: the pointer and length describe `message`.
        let sent = unsafe { libc::send(fd, message.as_ptr().cast(), message.len(), 0) };
        if sent < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(socket)
    }

    /// Read the next datagram of the answer.
    fn receive(socket: &OwnedFd, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            // SAFETY: the pointer and length describe `buffer`.
            let length = unsafe {
                libc::recv(
                    socket.as_raw_fd(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                    // Report the size of the datagram, not of what fitted.
                    libc::MSG_TRUNC,
                )
            };
            if length > buffer.len() as isize {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "netlink message too large",
                ));
            }
            if length >= 0 {
                return Ok(length as usize);
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    /// Hand the sockets in one datagram to `each`, and say whether it ends
    /// the answer.
    pub fn parse(mut datagram: &[u8], each: &mut impl FnMut(&[u8])) -> io::Result<bool> {
        while !datagram.is_empty() {
            let length = u32_at(datagram, 0).ok_or_else(malformed)? as usize;
            let kind = u16_at(datagram, 4).ok_or_else(malformed)?;
            let flags = u16_at(datagram, 6).ok_or_else(malformed)?;
            if length < HEADER || length > datagram.len() {
                return Err(malformed());
            }
            if i32::from(flags) & libc::NLM_F_DUMP_INTR != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "sockets changed while they were being listed",
                ));
            }
            let payload = &datagram[HEADER..length];
            // Both of these carry a status: zero, or an error number
            // negated. The end of a list that could not be finished is
            // marked with why, and is not the end of a complete one.
            let status = || u32_at(payload, 0).map(|status| status as i32);
            match i32::from(kind) {
                libc::NLMSG_DONE => match status() {
                    Some(status) if status < 0 => {
                        return Err(io::Error::from_raw_os_error(-status));
                    }
                    _ => return Ok(true),
                },
                libc::NLMSG_ERROR => match status().ok_or_else(malformed)? {
                    // An acknowledgement, which was not asked for.
                    0 => {}
                    status => return Err(io::Error::from_raw_os_error(status.saturating_neg())),
                },
                libc::NLMSG_OVERRUN => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "netlink messages were lost",
                    ));
                }
                _ if kind == SOCK_DIAG_BY_FAMILY => each(payload),
                _ => {}
            }
            datagram = &datagram[aligned(length).min(datagram.len())..];
        }
        Ok(false)
    }

    /// The attributes after a message's fixed part: each a length, a type
    /// and a value. Stops at the first that does not fit.
    pub fn attributes(mut bytes: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
        std::iter::from_fn(move || {
            let size = usize::from(u16_at(bytes, 0)?);
            let kind = u16_at(bytes, 2)?;
            if size < 4 || size > bytes.len() {
                return None;
            }
            let value = &bytes[4..size];
            bytes = &bytes[aligned(size).min(bytes.len())..];
            Some((kind, value))
        })
    }

    #[cfg(test)]
    pub mod tests {
        use super::*;

        pub fn attribute(kind: u16, value: &[u8]) -> Vec<u8> {
            let mut bytes = ((4 + value.len()) as u16).to_ne_bytes().to_vec();
            bytes.extend_from_slice(&kind.to_ne_bytes());
            bytes.extend_from_slice(value);
            bytes.resize(aligned(bytes.len()), 0);
            bytes
        }

        pub fn message(kind: u16, payload: &[u8]) -> Vec<u8> {
            let mut bytes = ((HEADER + payload.len()) as u32).to_ne_bytes().to_vec();
            bytes.extend_from_slice(&kind.to_ne_bytes());
            bytes.extend_from_slice(&[0; 10]);
            bytes.extend_from_slice(payload);
            bytes.resize(aligned(bytes.len()), 0);
            bytes
        }

        fn payloads(datagram: &[u8]) -> io::Result<(Vec<Vec<u8>>, bool)> {
            let mut seen = Vec::new();
            let done = parse(datagram, &mut |payload: &[u8]| seen.push(payload.to_vec()))?;
            Ok((seen, done))
        }

        #[test]
        fn hands_over_each_socket_until_the_end() {
            let mut datagram = message(SOCK_DIAG_BY_FAMILY, b"one!");
            datagram.extend(message(99, b"skip"));
            datagram.extend(message(SOCK_DIAG_BY_FAMILY, b"two!"));
            assert_eq!(
                payloads(&datagram).unwrap(),
                (vec![b"one!".to_vec(), b"two!".to_vec()], false)
            );
            datagram.extend(message(libc::NLMSG_DONE as u16, &[0; 4]));
            assert!(payloads(&datagram).unwrap().1);
            assert_eq!(payloads(&[]).unwrap(), (vec![], false));
        }

        #[test]
        fn says_when_the_list_was_interrupted() {
            let mut datagram = message(SOCK_DIAG_BY_FAMILY, b"one!");
            datagram[6..8].copy_from_slice(&(libc::NLM_F_DUMP_INTR as u16).to_ne_bytes());
            let error = payloads(&datagram).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Interrupted);

            let mut asked = 0;
            let answer = retrying(|| {
                asked += 1;
                if asked < 3 {
                    Err(io::Error::new(io::ErrorKind::Interrupted, "again"))
                } else {
                    Ok(asked)
                }
            });
            assert_eq!(answer.unwrap(), 3);
            let never: io::Result<()> =
                retrying(|| Err(io::Error::new(io::ErrorKind::Interrupted, "again")));
            assert!(never.is_err());
        }

        #[test]
        fn reports_errors_and_rejects_nonsense() {
            let mut refused = (-libc::EPERM).to_ne_bytes().to_vec();
            refused.extend_from_slice(&[0; 16]);
            let error = payloads(&message(libc::NLMSG_ERROR as u16, &refused)).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(libc::EPERM));

            // A list the kernel could not finish says so where it ends.
            let mut cut_short = message(SOCK_DIAG_BY_FAMILY, b"one!");
            cut_short.extend(message(
                libc::NLMSG_DONE as u16,
                &(-libc::ENOMEM).to_ne_bytes(),
            ));
            let error = payloads(&cut_short).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(libc::ENOMEM));
            // One that ends with nothing to say, or nothing at all, is whole.
            assert!(payloads(&message(libc::NLMSG_DONE as u16, &[])).unwrap().1);
            // An acknowledgement is not an error, nor an end.
            let mut acked = message(libc::NLMSG_ERROR as u16, &[0; 20]);
            acked.extend(message(SOCK_DIAG_BY_FAMILY, b"one!"));
            assert_eq!(payloads(&acked).unwrap(), (vec![b"one!".to_vec()], false));
            assert!(payloads(&message(libc::NLMSG_OVERRUN as u16, &[0; 4])).is_err());

            assert!(payloads(&[1, 2, 3]).is_err());
            let mut long = message(SOCK_DIAG_BY_FAMILY, b"one!");
            long[..4].copy_from_slice(&4096u32.to_ne_bytes());
            assert!(payloads(&long).is_err());
            let mut short = message(SOCK_DIAG_BY_FAMILY, b"one!");
            short[..4].copy_from_slice(&8u32.to_ne_bytes());
            assert!(payloads(&short).is_err());
        }

        #[test]
        fn reads_attributes_until_one_does_not_fit() {
            let mut bytes = attribute(1, b"abc");
            bytes.extend(attribute(2, b""));
            bytes.extend(attribute(3, b"defgh"));
            let read: Vec<_> = attributes(&bytes).collect();
            assert_eq!(
                read,
                vec![(1, &b"abc"[..]), (2, &b""[..]), (3, &b"defgh"[..])]
            );

            let mut broken = attribute(1, b"abc");
            broken.extend_from_slice(&2u16.to_ne_bytes());
            broken.extend_from_slice(&[9, 0, 1, 2]);
            assert_eq!(attributes(&broken).count(), 1);
            let mut overrun = attribute(1, b"abc");
            overrun[..2].copy_from_slice(&64u16.to_ne_bytes());
            assert_eq!(attributes(&overrun).count(), 0);
            assert_eq!(attributes(&[]).count(), 0);
        }
    }
}

/// TCP and UDP sockets (`inet_diag`).
mod inet {
    use super::diag::attributes;
    use super::{Listener, Proto};
    use std::io;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    const LISTEN: u8 = 10;
    const UNCONNECTED: u8 = 7;
    const INET_DIAG_SKV6ONLY: u16 = 11;
    /// `struct inet_diag_msg`.
    const MESSAGE: usize = 72;

    /// `struct inet_diag_req_v2`, for the sockets of `proto` that could be
    /// waiting: for TCP the kernel is asked only for those listening.
    ///
    /// Only those on `port` are asked for. The fewer there are to tell of,
    /// the less there is to go missing: told over several messages, a list
    /// can lose a socket that was there throughout to one closing ahead of
    /// it, with no word that it has.
    pub fn request(family: i32, proto: Proto, port: u16) -> Vec<u8> {
        let (protocol, states) = match proto {
            Proto::Tcp => (libc::IPPROTO_TCP, 1u32 << LISTEN),
            // A UDP socket with no peer is in the state TCP calls closed.
            // One that has a peer is a client's, and of no interest.
            Proto::Udp => (libc::IPPROTO_UDP, 1u32 << UNCONNECTED),
        };
        // Family, protocol, extensions, padding; states; then a socket id:
        // the source port in network order, and the rest of it (the other
        // port, addresses, interface, cookie) left empty to match any.
        let mut request = vec![family as u8, protocol as u8, 0, 0];
        request.extend_from_slice(&states.to_ne_bytes());
        request.extend_from_slice(&port.to_be_bytes());
        request.extend_from_slice(&[0; 46]);
        request
    }

    /// Whether `error` is the kernel saying it has no such family.
    pub fn unsupported(error: &io::Error) -> bool {
        matches!(
            error.raw_os_error(),
            Some(libc::ENOENT | libc::EAFNOSUPPORT)
        )
    }

    /// The socket in one message, if it is waiting.
    pub fn parse(message: &[u8], proto: Proto) -> Option<Listener> {
        // Family, state, timer, retransmits; then the socket id: source and
        // destination ports in network order, source address...
        let fixed = message.get(..MESSAGE)?;
        let (family, state) = (i32::from(fixed[0]), fixed[1]);
        let port = u16::from_be_bytes([fixed[4], fixed[5]]);
        let peer = u16::from_be_bytes([fixed[6], fixed[7]]);
        let waiting = match proto {
            Proto::Tcp => state == LISTEN,
            Proto::Udp => peer == 0,
        };
        if !waiting {
            return None;
        }
        let source = &fixed[8..24];
        let ip = match family {
            libc::AF_INET => IpAddr::V4(Ipv4Addr::new(source[0], source[1], source[2], source[3])),
            libc::AF_INET6 => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(source).ok()?)),
            _ => return None,
        };
        // Only said of IPv6 sockets. Without it, assume the narrower.
        let v6_only = attributes(&message[MESSAGE..])
            .find(|(kind, _)| *kind == INET_DIAG_SKV6ONLY)
            .map(|(_, value)| value.first() != Some(&0));
        // ...destination address, and the interface it is bound to.
        let device = u32::from_ne_bytes(fixed[40..44].try_into().ok()?);
        Some(Listener {
            addr: SocketAddr::new(ip, port),
            dual_stack: ip == IpAddr::V6(Ipv6Addr::UNSPECIFIED) && v6_only == Some(false),
            device,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::super::diag::tests::attribute;
        use super::*;

        fn message(family: i32, state: u8, port: u16, peer: u16, source: &[u8]) -> Vec<u8> {
            let mut bytes = vec![family as u8, state, 0, 0];
            bytes.extend_from_slice(&port.to_be_bytes());
            bytes.extend_from_slice(&peer.to_be_bytes());
            let mut address = source.to_vec();
            address.resize(16, 0);
            bytes.extend_from_slice(&address);
            bytes.resize(MESSAGE, 0);
            bytes
        }

        fn at(text: &str) -> SocketAddr {
            text.parse().unwrap()
        }

        #[test]
        fn asks_for_listening_tcp_and_every_udp() {
            let tcp = request(libc::AF_INET, Proto::Tcp, 0x1f90);
            assert_eq!(tcp.len(), 56);
            // The port, as it goes on the wire, and nothing else of the id.
            assert_eq!(&tcp[8..10], &[0x1f, 0x90]);
            assert!(tcp[10..].iter().all(|byte| *byte == 0));
            assert_eq!(
                &tcp[..4],
                &[libc::AF_INET as u8, libc::IPPROTO_TCP as u8, 0, 0]
            );
            assert_eq!(&tcp[4..8], &(1u32 << 10).to_ne_bytes());
            let udp = request(libc::AF_INET6, Proto::Udp, 53);
            assert_eq!(&udp[..2], &[libc::AF_INET6 as u8, libc::IPPROTO_UDP as u8]);
            // Only those with no peer: there can be any number with one.
            assert_eq!(&udp[4..8], &(1u32 << 7).to_ne_bytes());
        }

        #[test]
        fn reads_waiting_sockets() {
            let tcp = |bytes: &[u8]| parse(bytes, Proto::Tcp).map(|l| l.addr);
            let udp = |bytes: &[u8]| parse(bytes, Proto::Udp).map(|l| l.addr);
            let lo = [127, 0, 0, 1];
            assert_eq!(
                tcp(&message(libc::AF_INET, 10, 8080, 0, &lo)),
                Some(at("127.0.0.1:8080"))
            );
            // Established, not listening.
            assert_eq!(tcp(&message(libc::AF_INET, 1, 8080, 4000, &lo)), None);
            assert_eq!(
                udp(&message(libc::AF_INET, 7, 53, 0, &[0; 4])),
                Some(at("0.0.0.0:53"))
            );
            // Connected to a peer: a client's socket.
            assert_eq!(udp(&message(libc::AF_INET, 1, 4001, 53, &lo)), None);
            let mut v6 = [0u8; 16];
            v6[..4].copy_from_slice(&[0x20, 0x01, 0x0d, 0xb8]);
            v6[15] = 1;
            assert_eq!(
                tcp(&message(libc::AF_INET6, 10, 80, 0, &v6)),
                Some(at("[2001:db8::1]:80"))
            );
            assert_eq!(tcp(&message(libc::AF_UNIX, 10, 80, 0, &lo)), None);
            // The interface a socket is bound to, if it is.
            let mut bound = message(libc::AF_INET, 10, 80, 0, &[0; 4]);
            assert_eq!(parse(&bound, Proto::Tcp).unwrap().device, 0);
            bound[40..44].copy_from_slice(&3u32.to_ne_bytes());
            assert_eq!(parse(&bound, Proto::Tcp).unwrap().device, 3);
            assert_eq!(tcp(&[0; 20]), None);
        }

        #[test]
        fn knows_whether_an_ipv6_socket_takes_ipv4() {
            let dual = |source: &[u8], only: Option<u8>| {
                let mut bytes = message(libc::AF_INET6, 10, 80, 0, source);
                bytes.extend(attribute(3, b"other"));
                if let Some(only) = only {
                    bytes.extend(attribute(INET_DIAG_SKV6ONLY, &[only]));
                }
                parse(&bytes, Proto::Tcp).unwrap().dual_stack
            };
            assert!(dual(&[0; 16], Some(0)));
            assert!(!dual(&[0; 16], Some(1)));
            // Not said: assume it does not.
            assert!(!dual(&[0; 16], None));
            // Only a socket bound to every address can.
            let mut one = [0u8; 16];
            one[15] = 1;
            assert!(!dual(&one, Some(0)));
        }

        #[test]
        fn recognises_a_missing_family() {
            assert!(unsupported(&io::Error::from_raw_os_error(libc::ENOENT)));
            assert!(unsupported(&io::Error::from_raw_os_error(
                libc::EAFNOSUPPORT
            )));
            assert!(!unsupported(&io::Error::from_raw_os_error(libc::EPERM)));
        }
    }
}

/// Unix sockets (`unix_diag`).
mod unix {
    use super::diag::{attributes, u32_at};

    const UDIAG_SHOW_NAME: u32 = 1;
    const UDIAG_SHOW_VFS: u32 = 2;
    const UNIX_DIAG_NAME: u16 = 0;
    const UNIX_DIAG_VFS: u16 = 1;
    /// `struct unix_diag_msg`.
    const MESSAGE: usize = 16;

    /// What a socket being looked for is bound to.
    #[derive(Debug, PartialEq)]
    pub enum Bound {
        /// An abstract name, with its leading NUL.
        Abstract(Vec<u8>),
        /// A socket file: its inode, and the device of its filesystem, as
        /// the kernel reports them.
        File { inode: u32, device: u32 },
    }

    /// A device number as the kernel holds it, which is how it is reported
    /// here: twenty bits of minor below the major.
    pub fn kernel_device(major: u32, minor: u32) -> u32 {
        (major << 20) | (minor & 0xfffff)
    }

    #[derive(Debug, PartialEq)]
    pub struct Socket {
        kind: u8,
        state: u8,
        name: Vec<u8>,
        /// The inode and device of the file it is bound to, if it is.
        file: Option<(u32, u32)>,
    }

    impl Socket {
        /// Whether this is a listening, or datagram, socket bound to `bound`.
        pub fn waiting_on(&self, bound: &Bound) -> bool {
            let matches = match bound {
                Bound::Abstract(name) => self.file.is_none() && self.name == *name,
                // The same file: the name a socket was bound with is not
                // gone by, as another socket, in another place that goes by
                // the same path, may have been bound with it too.
                Bound::File { inode, device } => self.file == Some((*inode, *device)),
            };
            matches && self.waiting()
        }

        fn waiting(&self) -> bool {
            const LISTEN: u8 = 10;
            self.kind == libc::SOCK_DGRAM as u8 || self.state == LISTEN
        }

        /// Whether this may be the socket at `bound`, though it cannot be
        /// said to be: the same file by number, on what is reported as
        /// another device. It may be another file altogether, or the same
        /// one where the two devices are not reported alike. Not finding
        /// it is then not knowing.
        pub fn may_be(&self, bound: &Bound) -> bool {
            match bound {
                Bound::File { inode, .. } if !self.waiting_on(bound) => {
                    self.waiting()
                        && self
                            .file
                            .is_some_and(|(file_inode, _)| file_inode == *inode)
                }
                _ => false,
            }
        }
    }

    /// `struct unix_diag_req`, for the unix sockets that could be waiting,
    /// with their names and files: those listening, and those with no
    /// peer, which is where a datagram socket is until it is given one.
    /// Not asked for are the connections, of which there can be any number.
    pub fn request() -> Vec<u8> {
        const LISTEN: u32 = 10;
        const UNCONNECTED: u32 = 7;
        // Family, protocol, padding; states; inode; what to show; cookie.
        let mut request = vec![libc::AF_UNIX as u8, 0, 0, 0];
        request.extend_from_slice(&((1u32 << LISTEN) | (1 << UNCONNECTED)).to_ne_bytes());
        request.extend_from_slice(&0u32.to_ne_bytes());
        request.extend_from_slice(&(UDIAG_SHOW_NAME | UDIAG_SHOW_VFS).to_ne_bytes());
        request.extend_from_slice(&[0; 8]);
        request
    }

    /// The socket in one message: family, type, state, padding, inode and
    /// cookie, then attributes.
    pub fn parse(message: &[u8]) -> Option<Socket> {
        let fixed = message.get(..MESSAGE)?;
        let mut socket = Socket {
            kind: fixed[1],
            state: fixed[2],
            name: Vec::new(),
            file: None,
        };
        for (kind, value) in attributes(&message[MESSAGE..]) {
            match kind {
                UNIX_DIAG_NAME => socket.name = value.to_vec(),
                // struct unix_diag_vfs: inode, device.
                UNIX_DIAG_VFS => socket.file = u32_at(value, 0).zip(u32_at(value, 4)),
                _ => {}
            }
        }
        Some(socket)
    }

    #[cfg(test)]
    mod tests {
        use super::super::diag::tests::attribute;
        use super::*;

        fn socket(kind: u8, state: u8, name: Option<&[u8]>) -> Socket {
            let mut message = vec![libc::AF_UNIX as u8, kind, state, 0];
            message.extend_from_slice(&[0; 12]);
            message.extend(attribute(7, b"other"));
            if let Some(name) = name {
                message.extend(attribute(UNIX_DIAG_NAME, name));
                // Sockets with a path also say which file that is.
                if !name.starts_with(b"\0") {
                    let mut file = 77u32.to_ne_bytes().to_vec();
                    file.extend_from_slice(&5u32.to_ne_bytes());
                    message.extend(attribute(UNIX_DIAG_VFS, &file));
                }
            }
            parse(&message).unwrap()
        }

        fn named(name: &[u8]) -> Bound {
            Bound::Abstract(name.to_vec())
        }

        fn file(inode: u32, device: u32) -> Bound {
            Bound::File { inode, device }
        }

        #[test]
        fn asks_for_names_and_files() {
            let request = request();
            assert_eq!(request.len(), 24);
            assert_eq!(request[0], libc::AF_UNIX as u8);
            assert_eq!(&request[12..16], &3u32.to_ne_bytes());
            // Listening and unconnected only: not every connection there is.
            assert_eq!(&request[4..8], &((1u32 << 10) | (1 << 7)).to_ne_bytes());
        }

        #[test]
        fn knows_a_socket_by_its_file_or_abstract_name() {
            let path = socket(1, 10, Some(b"/run/a.sock\0"));
            // A socket with a path is known by its file, not by that name.
            assert!(path.waiting_on(&file(77, 5)));
            assert!(!path.waiting_on(&file(78, 5)));
            assert!(!path.waiting_on(&named(b"/run/a.sock\0")));
            // The same number on another device may be it, and may not.
            assert!(!path.waiting_on(&file(77, 6)));
            assert!(path.may_be(&file(77, 6)));
            assert!(!path.may_be(&file(77, 5)));
            assert!(!path.may_be(&file(78, 6)));
            assert!(!path.may_be(&named(b"/run/a.sock\0")));
            // A socket that is not waiting is not it either way.
            assert!(!socket(1, 1, Some(b"/run/a.sock\0")).may_be(&file(77, 6)));

            let abstract_ = socket(2, 7, Some(b"\0abstract"));
            assert!(abstract_.waiting_on(&named(b"\0abstract")));
            assert!(!abstract_.waiting_on(&named(b"abstract")));
            assert!(!abstract_.waiting_on(&file(77, 5)));

            let unbound = socket(1, 1, None);
            assert!(!unbound.waiting_on(&named(b"")));
            assert!(!unbound.waiting_on(&file(77, 5)));
            assert_eq!(parse(&[0; 8]), None);
        }

        #[test]
        fn only_waiting_sockets_count() {
            let waiting = |kind, state| socket(kind, state, Some(b"/s")).waiting_on(&file(77, 5));
            assert!(waiting(libc::SOCK_STREAM as u8, 10));
            assert!(!waiting(libc::SOCK_STREAM as u8, 1));
            assert!(waiting(libc::SOCK_DGRAM as u8, 7));
            assert!(waiting(libc::SOCK_SEQPACKET as u8, 10));
        }

        #[test]
        fn a_name_cannot_pose_as_a_record() {
            // What a forged line in /proc/net/unix would look like.
            let name =
                b"\0x\n0000000000000000: 00000002 00000000 00010000 0001 01 12345 /run/h.sock";
            let forged = socket(1, 10, Some(name));
            assert!(forged.waiting_on(&named(name)));
            assert!(!forged.waiting_on(&file(77, 5)));
        }

        #[test]
        fn encodes_a_device_as_the_kernel_does() {
            assert_eq!(kernel_device(0, 37), 37);
            assert_eq!(kernel_device(8, 1), 0x0080_0001);
            assert_eq!(kernel_device(254, 16), 0x0fe0_0010);
            assert_eq!(kernel_device(259, 0x12345), 0x1031_2345);
        }
    }
}

/// Whether `ip` is one of this host's own addresses.
pub fn is_local(proc: &Path, ip: IpAddr) -> io::Result<bool> {
    let ip = ip.to_canonical();
    Ok(ip.is_loopback() || local_addresses(proc)?.contains(&ip))
}

/// The addresses assigned to this host's interfaces.
pub fn local_addresses(proc: &Path) -> io::Result<Vec<IpAddr>> {
    let mut found = Vec::new();
    // The IPv4 routing table lists each address of the host as
    //     |-- 172.17.0.2
    //        /32 host LOCAL
    let routes = fs::read_to_string(proc.join("net/fib_trie"))?;
    let mut leaf = None;
    for line in routes.lines().map(str::trim) {
        if let Some(address) = line.strip_prefix("|-- ") {
            leaf = address.parse::<Ipv4Addr>().ok();
        } else if line == "/32 host LOCAL" {
            found.extend(leaf.map(IpAddr::V4));
        }
    }
    // The IPv6 one starts each line with the 32 hex digits of an address.
    match fs::read_to_string(proc.join("net/if_inet6")) {
        Ok(addresses) => found.extend(addresses.lines().filter_map(|line| {
            let digits = line.split_whitespace().next()?;
            let address = u128::from_str_radix(digits, 16).ok()?;
            (digits.len() == 32).then_some(IpAddr::V6(Ipv6Addr::from(address)))
        })),
        // There is no such table when IPv6 is not enabled.
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    found.sort();
    found.dedup();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, UdpSocket};
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::SocketAddr as UnixAddr;
    use std::os::unix::net::{UnixDatagram, UnixListener, UnixStream};
    use tempfile::TempDir;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn listener(text: &str, dual_stack: bool) -> Listener {
        Listener {
            addr: text.parse().unwrap(),
            dual_stack,
            device: 0,
        }
    }

    #[test]
    fn a_listener_covers_its_address_or_every_address() {
        let on =
            |bound: &str, target: &str, port| covers(&listener(bound, false), ip(target), port);
        assert!(on("127.0.0.1:80", "127.0.0.1", 80));
        assert!(!on("127.0.0.1:80", "127.0.0.1", 81));
        assert!(!on("127.0.0.1:80", "10.0.0.5", 80));
        assert!(on("0.0.0.0:80", "10.0.0.5", 80));
        assert!(!on("0.0.0.0:80", "::1", 80));
        assert!(on("[::]:80", "::1", 80));
        assert!(on("[::1]:80", "::1", 80));
        assert!(!on("[::1]:80", "127.0.0.1", 80));
        assert!(on("[::ffff:10.0.0.5]:80", "10.0.0.5", 80));
        assert!(on("10.0.0.5:80", "::ffff:10.0.0.5", 80));
        // Every IPv6 address is IPv4 too only for a socket that takes both.
        assert!(!on("[::]:80", "10.0.0.5", 80));
        assert!(covers(&listener("[::]:80", true), ip("10.0.0.5"), 80));
        assert!(!covers(&listener("[::]:80", true), ip("10.0.0.5"), 81));
        // Every IPv4 address, as an IPv6 socket holds it.
        assert!(on("[::ffff:0.0.0.0]:80", "10.0.0.5", 80));
        assert!(on("[::ffff:0.0.0.0]:80", "::ffff:127.0.0.1", 80));
        assert!(!on("[::ffff:0.0.0.0]:80", "::1", 80));
    }

    #[test]
    fn finds_the_device_of_a_mount() {
        let mounts = "22 28 0:21 / /sys rw - sysfs sysfs rw\n36 28 254:16 / / rw,relatime - ext4 /dev/vda1 rw\n40 36 0:44 /sub /data rw - btrfs /dev/sdb rw,subvol=/sub\n";
        assert_eq!(mount_device(mounts, 36), Some(0x0fe0_0010));
        assert_eq!(mount_device(mounts, 40), Some(44));
        assert_eq!(mount_device(mounts, 22), Some(21));
        assert_eq!(mount_device(mounts, 99), None);
        assert_eq!(mount_device("", 1), None);
        assert_eq!(mount_device("36 28 nonsense / /\n", 36), None);
        // Wherever these tests keep their files, it is on a mount.
        let dir = TempDir::new().unwrap();
        assert!(filesystem_of(dir.path().to_str().unwrap()).is_some());
        assert_eq!(filesystem_of("/nonexistent/path"), None);
    }

    #[test]
    fn sees_real_listeners() {
        // Each socket is held while asked about, and asked about at an
        // address nothing else in these tests binds, so that a port passing
        // to another test cannot change the answer.
        let at = |proto, target: &str, port| {
            let found = listeners(proto, port).unwrap();
            // Asked for by port, no other is told of.
            assert!(found.iter().all(|l| l.addr.port() == port));
            found.iter().any(|l| covers(l, ip(target), port))
        };
        let tcp = TcpListener::bind("127.0.0.71:0").unwrap();
        let port = tcp.local_addr().unwrap().port();
        assert!(at(Proto::Tcp, "127.0.0.71", port));
        assert!(!at(Proto::Tcp, "127.0.0.72", port));
        assert!(!at(Proto::Udp, "127.0.0.71", port));

        let udp = UdpSocket::bind("127.0.0.73:0").unwrap();
        let port = udp.local_addr().unwrap().port();
        assert!(at(Proto::Udp, "127.0.0.73", port));
        assert!(!at(Proto::Tcp, "127.0.0.73", port));
        // Once it has a peer it is a client's socket, not a listener.
        udp.connect("127.0.0.73:9").unwrap();
        assert!(!at(Proto::Udp, "127.0.0.73", port));
    }

    #[test]
    fn knows_whether_a_real_ipv6_listener_takes_ipv4() {
        // Not every test environment has IPv6.
        let Ok(both) = TcpListener::bind("[::]:0") else {
            return;
        };
        let port = both.local_addr().unwrap().port();
        let found = listeners(Proto::Tcp, port).unwrap();
        let ours: Vec<_> = found.iter().filter(|l| l.addr.port() == port).collect();
        assert_eq!(ours.len(), 1);
        // std leaves the system default, which is to take both.
        let system = fs::read_to_string("/proc/sys/net/ipv6/bindv6only").unwrap();
        assert_eq!(ours[0].dual_stack, system.trim() == "0");
        assert_eq!(covers(ours[0], ip("127.0.0.1"), port), ours[0].dual_stack);
    }

    #[test]
    fn sees_real_unix_listeners() {
        let dir = TempDir::new().unwrap();
        let stream = dir.path().join("stream.sock");
        let dgram = dir.path().join("dgram.sock");
        let path = |p: &Path| p.to_str().unwrap().to_string();

        assert!(!unix_listener(&path(&stream)).unwrap());
        let listener = UnixListener::bind(&stream).unwrap();
        assert!(unix_listener(&path(&stream)).unwrap());
        // A connection to it is not itself a listener on that path.
        let _client = UnixStream::connect(&stream).unwrap();
        let (_accepted, _) = listener.accept().unwrap();
        drop(listener);
        assert!(!unix_listener(&path(&stream)).unwrap());

        let _socket = UnixDatagram::bind(&dgram).unwrap();
        assert!(unix_listener(&path(&dgram)).unwrap());

        let name = format!("toolshed-healthcheck-net-{}", std::process::id());
        assert!(!unix_listener(&format!("@{name}")).unwrap());
        let addr = UnixAddr::from_abstract_name(&name).unwrap();
        let _abstract = UnixListener::bind_addr(&addr).unwrap();
        assert!(unix_listener(&format!("@{name}")).unwrap());
        assert!(!unix_listener(&name).unwrap());
    }

    #[test]
    fn a_replaced_socket_file_is_not_the_old_listener() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("h.sock");
        let name = path.to_str().unwrap();
        let listener = UnixListener::bind(&path).unwrap();
        assert!(unix_listener(name).unwrap());

        // The listener lives on, still named for the path, but the path
        // now belongs to a socket that is bound and not listening.
        fs::remove_file(&path).unwrap();
        assert!(!unix_listener(name).unwrap());
        let bound = bind_without_listening(&path);
        assert!(UnixStream::connect(&path).is_err());
        assert!(!unix_listener(name).unwrap());
        drop(bound);
        drop(listener);

        // Something that is not a socket at all.
        fs::remove_file(&path).unwrap();
        fs::write(&path, "x").unwrap();
        assert!(!unix_listener(name).unwrap());
        assert!(!unix_listener(&format!("{name}/child")).unwrap());
    }

    /// A stream socket bound to `path` that never listens.
    fn bind_without_listening(path: &Path) -> std::os::fd::OwnedFd {
        use std::os::fd::FromRawFd;
        use std::os::unix::ffi::OsStrExt;
        // SAFETY: socket has no preconditions.
        let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
        assert!(fd >= 0);
        // SAFETY: fd was just opened, and is owned by nothing else.
        let socket = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) };
        // SAFETY: a zeroed sockaddr_un is valid, and the path fits in it.
        let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
        let bytes = path.as_os_str().as_bytes();
        assert!(bytes.len() < addr.sun_path.len());
        for (to, from) in addr.sun_path.iter_mut().zip(bytes) {
            *to = *from as libc::c_char;
        }
        let size = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
        // SAFETY: addr is a valid sockaddr_un of the given size.
        let bound = unsafe { libc::bind(fd, (&raw const addr).cast(), size) };
        assert_eq!(bound, 0);
        socket
    }

    #[test]
    fn a_socket_name_cannot_forge_a_listener() {
        // An abstract name whose second line reads, in /proc/net/unix, as
        // a record for a listening socket at a path nothing is bound to.
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("forged.sock");
        let forged = format!(
            "x\n0000000000000000: 00000002 00000000 00010000 0001 01 12345 {}",
            target.display()
        );
        let addr = UnixAddr::from_abstract_name(&forged).unwrap();
        let _listener = UnixListener::bind_addr(&addr).unwrap();
        let table = fs::read_to_string("/proc/net/unix").unwrap();
        assert!(
            table
                .lines()
                .any(|line| line.ends_with(target.to_str().unwrap()))
        );
        assert!(!unix_listener(target.to_str().unwrap()).unwrap());
    }

    #[test]
    fn reads_the_address_tables() {
        let proc = TempDir::new().unwrap();
        fs::create_dir(proc.path().join("net")).unwrap();
        fs::write(
            proc.path().join("net/fib_trie"),
            "Main:
  +-- 0.0.0.0/0 3 0 4
     |-- 0.0.0.0
        /0 universe UNICAST
     +-- 127.0.0.0/8 2 0 2
           |-- 127.0.0.0
              /8 host LOCAL
           |-- 127.0.0.1
              /32 host LOCAL
        |-- 127.255.255.255
           /32 link BROADCAST
     +-- 172.16.0.0/14 3 0 6
           |-- 172.17.0.0
              /16 link UNICAST
           |-- 172.17.0.2
              /32 host LOCAL
           |-- 172.17.0.9
              /32 link UNICAST
Local:
           |-- 172.17.0.2
              /32 host LOCAL
",
        )
        .unwrap();
        // No IPv6 table.
        assert_eq!(
            local_addresses(proc.path()).unwrap(),
            vec![ip("127.0.0.1"), ip("172.17.0.2")]
        );
        assert!(is_local(proc.path(), ip("172.17.0.2")).unwrap());
        assert!(is_local(proc.path(), ip("::ffff:172.17.0.2")).unwrap());
        // On the same network, but another host's.
        assert!(!is_local(proc.path(), ip("172.17.0.9")).unwrap());
        assert!(!is_local(proc.path(), ip("172.17.0.0")).unwrap());

        fs::write(
            proc.path().join("net/if_inet6"),
            "fe80000000000000505400fffe4efd2b 02 40 20 80   eth0\n00000000000000000000000000000001 01 80 10 80       lo\njunk\n",
        )
        .unwrap();
        assert!(is_local(proc.path(), ip("fe80::5054:ff:fe4e:fd2b")).unwrap());
        assert!(!is_local(proc.path(), ip("fe80::1")).unwrap());

        fs::remove_file(proc.path().join("net/fib_trie")).unwrap();
        assert!(is_local(proc.path(), ip("172.17.0.2")).is_err());
    }

    #[test]
    fn knows_its_own_addresses() {
        let proc = Path::new(PROC);
        assert!(is_local(proc, ip("127.0.0.1")).unwrap());
        assert!(is_local(proc, ip("127.8.9.10")).unwrap());
        assert!(is_local(proc, ip("::1")).unwrap());
        assert!(is_local(proc, ip("::ffff:127.0.0.1")).unwrap());
        // TEST-NET-1 is never assigned.
        assert!(!is_local(proc, ip("192.0.2.1")).unwrap());
        for own in local_addresses(proc).unwrap() {
            assert!(is_local(proc, own).unwrap(), "{own}");
        }
    }
}
