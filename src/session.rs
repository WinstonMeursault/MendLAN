use snow::{Builder, HandshakeState, TransportState};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

const PROTOCOL: &str = "Noise_NN_25519_ChaChaPoly_BLAKE2s";
/// Bind the requested capability to the handshake before either side approves.
#[derive(Clone, Copy, Debug)]
pub enum Purpose {
    Diagnostics,
    Attended,
    Upload,
    Download,
    Command,
}

impl Purpose {
    fn prologue(self) -> &'static [u8] {
        match self {
            Self::Attended => b"MendLAN/6/attended",
            Self::Diagnostics => b"MendLAN/1",
            Self::Upload => b"MendLAN/2/upload",
            Self::Download => b"MendLAN/2/download",
            Self::Command => b"MendLAN/3/command",
        }
    }
}
pub struct Session {
    socket: TcpStream,
    cipher: TransportState,
    stop: Option<Arc<AtomicBool>>,
}

fn invalid(e: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

fn write_frame(socket: &mut TcpStream, data: &[u8]) -> io::Result<()> {
    socket.write_all(&u16::try_from(data.len()).map_err(invalid)?.to_be_bytes())?;
    socket.write_all(data)
}

// A Windows socket clone may not wake a pending receive on the original
// handle. Retry short timeouts inside read_exact so partial frames survive.
struct Cancellable<'a> {
    socket: &'a mut TcpStream,
    stop: &'a AtomicBool,
}
impl Read for Cancellable<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        while !self.stop.load(Ordering::Acquire) {
            match self.socket.read(bytes) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                other => return other,
            }
        }
        Err(io::ErrorKind::ConnectionAborted.into())
    }
}

fn read_frame(socket: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut len = [0; 2];
    socket.read_exact(&mut len)?;
    let n = u16::from_be_bytes(len) as usize;
    if n == 0 || n > buf.len() {
        return Err(invalid("bad frame length"));
    }
    socket.read_exact(&mut buf[..n])?;
    Ok(n)
}

fn handshake(socket: &mut TcpStream, state: &mut HandshakeState) -> io::Result<()> {
    let mut buf = [0; 128];
    while !state.is_handshake_finished() {
        if state.is_my_turn() {
            let n = state.write_message(&[], &mut buf).map_err(invalid)?;
            write_frame(socket, &buf[..n])?;
        } else {
            let n = read_frame(socket, &mut buf)?;
            state.read_message(&buf[..n], &mut []).map_err(invalid)?;
        }
    }
    Ok(())
}

impl Session {
    pub fn pair(
        socket: TcpStream,
        client: bool,
        approve: impl FnOnce(&str) -> bool,
    ) -> io::Result<Self> {
        Self::pair_for(socket, client, Purpose::Diagnostics, approve)
    }

    pub fn pair_for(
        mut socket: TcpStream,
        client: bool,
        purpose: Purpose,
        approve: impl FnOnce(&str) -> bool,
    ) -> io::Result<Self> {
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_secs(10)))?;
        socket.set_write_timeout(Some(Duration::from_secs(10)))?;
        let builder = Builder::new(PROTOCOL.parse().map_err(invalid)?)
            .prologue(purpose.prologue())
            .map_err(invalid)?;
        let mut state = if client {
            builder.build_initiator()
        } else {
            builder.build_responder()
        }
        .map_err(invalid)?;
        handshake(&mut socket, &mut state)?;
        // Authenticate this ephemeral channel by comparing the transcript on both screens.
        let code = state.get_handshake_hash()[..10]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| format!("{:02X}{:02X}", b[0], b[1]))
            .collect::<Vec<_>>()
            .join("-");
        if !approve(&code) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "pairing declined",
            ));
        }
        socket.set_read_timeout(Some(Duration::from_secs(90)))?;
        let mut session = Self {
            socket,
            cipher: state.into_transport_mode().map_err(invalid)?,
            stop: None,
        };
        session.send(b"approved")?;
        if session.receive()? != b"approved" {
            return Err(invalid("peer approval missing"));
        }
        Ok(session)
    }

    pub fn set_timeout(&self, limit: Duration) -> io::Result<()> {
        self.socket.set_read_timeout(Some(limit))?;
        self.socket.set_write_timeout(Some(limit))
    }

    /// Only the attended host uses this mode. Its control loop enforces the frame deadline.
    pub fn interrupt_handle(&mut self) -> io::Result<impl FnOnce() + use<>> {
        self.socket
            .set_read_timeout(Some(Duration::from_millis(100)))?;
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        let socket = self.socket.try_clone()?;
        Ok(move || {
            stop.store(true, Ordering::Release);
            let _ = socket.shutdown(std::net::Shutdown::Both);
        })
    }

    pub fn send(&mut self, data: &[u8]) -> io::Result<()> {
        let mut buf = vec![0; 65535];
        let n = self.cipher.write_message(data, &mut buf).map_err(invalid)?;
        write_frame(&mut self.socket, &buf[..n])
    }

    pub fn receive(&mut self) -> io::Result<Vec<u8>> {
        let mut buf = vec![0; 65535];
        let n = match &self.stop {
            Some(stop) => read_frame(
                &mut Cancellable {
                    socket: &mut self.socket,
                    stop,
                },
                &mut buf,
            )?,
            None => read_frame(&mut self.socket, &mut buf)?,
        };
        let mut plain = vec![0; n];
        let size = self
            .cipher
            .read_message(&buf[..n], &mut plain)
            .map_err(invalid)?;
        plain.truncate(size);
        Ok(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    #[test]
    fn diagnostic_consent_cannot_authorize_maintenance() {
        for purpose in [
            Purpose::Upload,
            Purpose::Download,
            Purpose::Command,
            Purpose::Attended,
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let host = std::thread::spawn(move || {
                Session::pair(listener.accept().unwrap().0, false, |_| true)
            });
            assert!(
                Session::pair_for(TcpStream::connect(addr).unwrap(), true, purpose, |_| true)
                    .is_err()
            );
            assert!(host.join().unwrap().is_err());
        }
    }
    #[test]
    fn interrupted_reads_keep_partial_bytes_until_the_next_chunk() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut socket = listener.accept().unwrap().0;
        socket
            .set_read_timeout(Some(Duration::from_millis(30)))
            .unwrap();
        peer.write_all(&[0]).unwrap();
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(110));
            peer.write_all(&[3, 1]).unwrap();
            std::thread::sleep(Duration::from_millis(110));
            peer.write_all(&[2, 3]).unwrap();
        });
        let stop = AtomicBool::new(false);
        let mut buf = [0; 3];
        assert_eq!(
            read_frame(
                &mut Cancellable {
                    socket: &mut socket,
                    stop: &stop
                },
                &mut buf
            )
            .unwrap(),
            3
        );
        assert_eq!(buf, [1, 2, 3]);
        sender.join().unwrap();
    }
    #[test]
    fn silent_peer_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let _peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut socket = listener.accept().unwrap().0;
        socket
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let err = read_frame(&mut socket, &mut [0; 32]).unwrap_err();
        assert!(matches!(
            err.kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ));
    }
    #[test]
    fn fresh_codes_and_refusal() {
        let mut previous = String::new();
        for accept in [true, true, false] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let host = std::thread::spawn(move || {
                let mut shown = String::new();
                let pair = Session::pair(listener.accept().unwrap().0, false, |code| {
                    shown = code.into();
                    accept
                });
                assert_eq!(pair.is_ok(), accept);
                shown
            });
            let mut shown = String::new();
            let pair = Session::pair(TcpStream::connect(addr).unwrap(), true, |code| {
                shown = code.into();
                true
            });
            assert_eq!(pair.is_ok(), accept);
            assert_eq!(shown, host.join().unwrap());
            assert_ne!(previous, shown);
            previous = shown;
        }
    }
}
