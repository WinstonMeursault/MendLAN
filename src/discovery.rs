//! Passive discovery of opted-in diagnostic listeners. Beacons are unauthenticated.
use socket2::{Domain, Socket, Type};
use std::{
    collections::BTreeSet,
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket},
    sync::mpsc,
    time::{Duration, Instant},
};

const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 76);
const PORT: u16 = 49760;
#[derive(Clone, Copy)]
pub enum Kind {
    Diagnostic,
    Session,
}
impl Kind {
    fn prefix(self) -> &'static [u8] {
        match self {
            Self::Diagnostic => b"MendLAN/1/diagnose ",
            Self::Session => b"MendLAN/7/session ",
        }
    }
}
pub const HINT: &str = "Try the displayed IP:port manually. Check the interface, firewall and hotspot client isolation. If peers are isolated, use another trusted LAN or a cable.";

fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || ip.is_loopback()
}

fn parse(kind: Kind, source: SocketAddr, packet: &[u8]) -> Option<SocketAddrV4> {
    let SocketAddr::V4(source) = source else {
        return None;
    };
    let bytes = packet.strip_prefix(kind.prefix())?;
    let port = u16::from_be_bytes(bytes.try_into().ok()?);
    (port != 0 && local(*source.ip())).then(|| SocketAddrV4::new(*source.ip(), port))
}

fn mask(ip: Ipv4Addr) -> Option<Ipv4Addr> {
    if_addrs::get_if_addrs()
        .ok()?
        .into_iter()
        .find_map(|item| match item.addr {
            if_addrs::IfAddr::V4(v4) if v4.ip == ip && (1..=32).contains(&v4.prefixlen) => {
                Some(Ipv4Addr::from(u32::MAX << (32 - v4.prefixlen)))
            }
            _ => None,
        })
}

fn broadcast(ip: Ipv4Addr, mask: Ipv4Addr) -> Option<Ipv4Addr> {
    let dest = ip | !mask;
    (!ip.is_loopback() && mask.to_bits().count_ones() <= 30 && local(dest)).then_some(dest)
}

fn announce(kind: Kind, addr: SocketAddrV4, rx: mpsc::Receiver<()>) -> io::Result<()> {
    let socket = UdpSocket::bind((*addr.ip(), 0))?;
    let multicast = socket2::SockRef::from(&socket)
        .set_multicast_if_v4(addr.ip())
        .and_then(|_| socket.set_multicast_ttl_v4(1))
        .is_ok();
    let subnet = mask(*addr.ip())
        .and_then(|m| broadcast(*addr.ip(), m))
        .filter(|_| socket.set_broadcast(true).is_ok());
    let packet = [kind.prefix(), &addr.port().to_be_bytes()].concat();
    loop {
        let sent = multicast && socket.send_to(&packet, (GROUP, PORT)).is_ok();
        let fallback = subnet.is_some_and(|ip| socket.send_to(&packet, (ip, PORT)).is_ok());
        if !sent && !fallback {
            return Err(io::Error::other("no usable announcement route"));
        }
        if rx.recv_timeout(Duration::from_millis(700)) != Err(mpsc::RecvTimeoutError::Timeout) {
            return Ok(());
        }
    }
}

pub fn accept(
    listener: &TcpListener,
    kind: Option<Kind>,
    cancelled: impl Fn() -> bool,
) -> io::Result<(TcpStream, SocketAddr)> {
    let wait = || {
        listener.set_nonblocking(true)?;
        while !cancelled() {
            match listener.accept() {
                Ok((stream, peer)) => {
                    stream.set_nonblocking(false)?;
                    return Ok((stream, peer));
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(75))
                }
                Err(err) => return Err(err),
            }
        }
        Err(io::ErrorKind::Interrupted.into())
    };
    let Some(kind) = kind else { return wait() };
    let address = listener.local_addr()?;
    let SocketAddr::V4(addr) = address else {
        eprintln!("IPv6 requires manual connection.");
        return wait();
    };
    if !local(*addr.ip()) {
        eprintln!("Announcements require a private IPv4 address. Use manual connection.");
        return wait();
    }
    let (stop, rx) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            if let Err(e) = announce(kind, addr, rx) {
                eprintln!("Announcement unavailable ({e}). Manual connection still enabled.");
            }
        });
        let connection = wait();
        drop(stop);
        connection
    })
}

pub fn discover(
    kind: Kind,
    interface: Ipv4Addr,
    seconds: u64,
) -> io::Result<BTreeSet<SocketAddrV4>> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, None)?;
    socket.set_reuse_address(true)?;
    socket.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT).into())?;
    let socket: UdpSocket = socket.into();
    let selected = if interface.is_unspecified() {
        None
    } else {
        Some(mask(interface).ok_or_else(|| io::Error::other("interface address not found"))?)
    };
    if socket.join_multicast_v4(&GROUP, &interface).is_err() {
        eprintln!("Multicast unavailable; listening for subnet announcements.");
    }
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut found = BTreeSet::new();
    let mut bytes = [0; 65535];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if left.is_zero() || found.len() >= 64 {
            break;
        }
        socket.set_read_timeout(Some(left))?;
        match socket.recv_from(&mut bytes) {
            Ok((n, source)) => {
                if let Some(addr) = parse(kind, source, &bytes[..n])
                    && selected.is_none_or(|m| (*addr.ip() & m) == (interface & m))
                {
                    found.insert(addr);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subnet_only() {
        let ip = Ipv4Addr::new(192, 168, 5, 5);
        assert_eq!(
            broadcast(ip, Ipv4Addr::new(255, 255, 255, 240)),
            Some(Ipv4Addr::new(192, 168, 5, 15))
        );
        for m in [
            Ipv4Addr::UNSPECIFIED,
            Ipv4Addr::BROADCAST,
            Ipv4Addr::new(255, 255, 255, 254),
        ] {
            assert_eq!(broadcast(ip, m), None);
        }
        assert_eq!(
            broadcast(Ipv4Addr::LOCALHOST, Ipv4Addr::new(255, 0, 0, 0)),
            None
        );
    }
    #[test]
    fn only_exact_private_announcements() {
        let source = "192.168.1.2:1234".parse().unwrap();
        let kind = Kind::Diagnostic;
        let packet = [kind.prefix(), &49761u16.to_be_bytes()].concat();
        assert!(parse(Kind::Session, source, &packet).is_none());
        let live = [Kind::Session.prefix(), &49761u16.to_be_bytes()].concat();
        assert!(parse(kind, source, &live).is_none());
        assert!(parse(Kind::Session, source, &live).is_some());
        assert_eq!(
            parse(kind, source, &packet).unwrap().to_string(),
            "192.168.1.2:49761"
        );
        for bad in [
            b"".as_slice(),
            kind.prefix(),
            b"MendLAN/1/diagnose \0\0",
            b"MendLAN/1/diagnose 1.2.3.4:1234",
            b"MendLAN/1/command xx",
        ] {
            assert!(parse(kind, source, bad).is_none());
        }
        assert!(parse(kind, "203.0.113.1:1234".parse().unwrap(), &packet).is_none());
    }
}
