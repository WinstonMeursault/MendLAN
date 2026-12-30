use crate::diagnostics::Report;
use mendlan::session::Session;
use serde::{Deserialize, Serialize};
use std::io;

const LIMIT: usize = 4 * 1024 * 1024;
const CHUNK: usize = 60 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u8,
    hours: u16,
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "unsupported or invalid diagnostic request",
    )
}
fn parse(data: &[u8]) -> io::Result<u16> {
    let request: Request = serde_json::from_slice(data).map_err(|_| invalid())?;
    if request.version != 1 || !(1..=720).contains(&request.hours) {
        return Err(invalid());
    }
    Ok(request.hours)
}

pub fn serve(
    mut channel: Session,
    collect: impl FnOnce(u16) -> io::Result<Report>,
) -> io::Result<()> {
    let hours = parse(&channel.receive()?)?;
    let bytes = serde_json::to_vec(&collect(hours)?)?;
    if bytes.len() > LIMIT {
        return Err(io::Error::other("report too large"));
    }
    channel.send(&(bytes.len() as u32).to_be_bytes())?;
    for chunk in bytes.chunks(CHUNK) {
        channel.send(chunk)?;
    }
    if channel.receive()? != b"received" {
        return Err(io::Error::other("missing delivery confirmation"));
    }
    Ok(())
}

pub fn request(mut channel: Session, hours: u16) -> io::Result<Report> {
    channel.send(&serde_json::to_vec(&Request { version: 1, hours })?)?;
    let len = u32::from_be_bytes(channel.receive()?.try_into().map_err(|_| invalid())?) as usize;
    if len == 0 || len > LIMIT {
        return Err(io::Error::other("invalid report length"));
    }
    let mut data = Vec::with_capacity(len);
    while data.len() < len {
        let part = channel.receive()?;
        if part.len() != CHUNK.min(len - data.len()) {
            return Err(io::Error::other("truncated or oversized report"));
        }
        data.extend(part);
    }
    let report = serde_json::from_slice(&data)?;
    channel.send(b"received")?;
    Ok(report)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    #[test]
    fn strict_requests() {
        for bad in [
            r#"{"version":2,"hours":1}"#,
            r#"{"version":1,"hours":721}"#,
            r#"{"version":1,"hours":1,"command":"echo"}"#,
            r#"{"version":1,"hours":0}"#,
        ] {
            assert!(parse(bad.as_bytes()).is_err());
        }
    }
    pub(crate) fn pair() -> (Session, Session) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = std::thread::spawn(move || {
            Session::pair(listener.accept().unwrap().0, false, |_| true).unwrap()
        });
        let client = Session::pair(TcpStream::connect(addr).unwrap(), true, |_| true).unwrap();
        (host.join().unwrap(), client)
    }
    #[test]
    fn disconnect_before_ack_is_not_success() {
        let (host, mut client) = pair();
        let task = std::thread::spawn(move || {
            serve(host, |_| {
                Ok(serde_json::from_str(
                    r#"{"start":"s","end":"e","drivers":[],"events":[],"issues":[]}"#,
                )?)
            })
        });
        client.send(br#"{"version":1,"hours":1}"#).unwrap();
        client.receive().unwrap();
        client.receive().unwrap();
        drop(client);
        assert!(task.join().unwrap().is_err());
    }
    #[test]
    fn transfer() {
        let (host, client) = pair();
        let task = std::thread::spawn(move || {
            serve(host, |hours| {
                assert_eq!(hours, 72);
                Ok(serde_json::from_value(
                    serde_json::json!({"start":"s","end":"e","drivers":[],"events":[],"issues":["测试".repeat(20000)]}),
                )?)
            })
        });
        assert_eq!(
            request(client, 72).unwrap().json()["issues"][0],
            "测试".repeat(20000)
        );
        task.join().unwrap().unwrap();
    }
    #[test]
    fn reject_bad_reports() {
        for len in [42, LIMIT + 1] {
            let (mut host, client) = pair();
            let task = std::thread::spawn(move || {
                host.receive().unwrap();
                host.send(&(len as u32).to_be_bytes()).unwrap();
            });
            assert!(request(client, 24).is_err());
            task.join().unwrap();
        }
    }
}
