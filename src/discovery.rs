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
const PREFIX: &[u8] = b"MendLAN/1/diagnose ";
pub const HINT: &str = "Try the displayed IP:port manually. Check the interface, firewall and hotspot client isolation. If peers are isolated, use another trusted LAN or a cable.";

fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || ip.is_loopback()
}

fn parse(source: SocketAddr, packet: &[u8]) -> Option<SocketAddrV4> {
    let SocketAddr::V4(source) = source else {
        return None;
    };
    let bytes = packet.strip_prefix(PREFIX)?;
    let port = u16::from_be_bytes(bytes.try_into().ok()?);
    (port != 0 && local(*source.ip())).then(|| SocketAddrV4::new(*source.ip(), port))
}

fn announce(addr: SocketAddrV4, rx: mpsc::Receiver<()>) -> io::Result<()> {
    let socket = UdpSocket::bind((*addr.ip(), 0))?;
    socket2::SockRef::from(&socket).set_multicast_if_v4(addr.ip())?;
    socket.set_multicast_ttl_v4(1)?;
    let packet = [PREFIX, &addr.port().to_be_bytes()].concat();
    loop {
        socket.send_to(&packet, (GROUP, PORT))?;
        if rx.recv_timeout(Duration::from_millis(700)) != Err(mpsc::RecvTimeoutError::Timeout) {
            return Ok(());
        }
    }
}

pub fn accept(listener: &TcpListener) -> io::Result<(TcpStream, SocketAddr)> {
    let address = listener.local_addr()?;
    let SocketAddr::V4(addr) = address else {
        eprintln!("IPv6 requires manual connection.");
        return listener.accept();
    };
    if !local(*addr.ip()) {
        eprintln!("Announcements require a private IPv4 address. Use manual connection.");
        return listener.accept();
    }
    let (stop, rx) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            if let Err(e) = announce(addr, rx) {
                eprintln!("Announcement unavailable ({e}). Manual connection still enabled.");
            }
        });
        let connection = listener.accept();
        drop(stop);
        connection
    })
}

pub fn discover(interface: Ipv4Addr, seconds: u64) -> io::Result<BTreeSet<SocketAddrV4>> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, None)?;
    socket.set_reuse_address(true)?;
    socket.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT).into())?;
    let socket: UdpSocket = socket.into();
    socket.join_multicast_v4(&GROUP, &interface)?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut found = BTreeSet::new();
    let mut bytes = [0; 256];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if left.is_zero() || found.len() >= 64 {
            break;
        }
        socket.set_read_timeout(Some(left))?;
        match socket.recv_from(&mut bytes) {
            Ok((n, source)) => {
                if let Some(addr) = parse(source, &bytes[..n]) {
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
    fn only_exact_private_announcements() {
        let source = "192.168.1.2:1234".parse().unwrap();
        let packet = [PREFIX, &49761u16.to_be_bytes()].concat();
        assert_eq!(
            parse(source, &packet).unwrap().to_string(),
            "192.168.1.2:49761"
        );
        for bad in [
            b"".as_slice(),
            PREFIX,
            b"MendLAN/1/diagnose \0\0",
            b"MendLAN/1/diagnose 1.2.3.4:1234",
            b"MendLAN/1/command xx",
        ] {
            assert!(parse(source, bad).is_none());
        }
        assert!(parse("203.0.113.1:1234".parse().unwrap(), &packet).is_none());
    }
}
