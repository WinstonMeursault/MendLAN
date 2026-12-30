use crate::{approve, confirm, listen};
use mendlan::session::{Purpose, Session};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    path::Path,
    time::Duration,
};
use tempfile::NamedTempFile;

const MAX: u64 = 1024 * 1024 * 1024;
const CHUNK: usize = 60 * 1024;

// Only this endpoint's operator supplies a path. No paths travel over the wire.
pub fn run(address: SocketAddr, path: &Path, client: bool, sending: bool) -> io::Result<()> {
    let path = std::path::absolute(path)?;
    let exists = match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => true,
        Ok(_) => {
            return Err(io::Error::other(
                "expected a regular file, not a directory or link",
            ));
        }
        Err(e) if !sending && e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    let replace = exists && !sending;
    eprintln!(
        "{} {:?}",
        if sending {
            "Send local file"
        } else {
            "Receive into"
        },
        path
    );
    if replace {
        eprintln!("Existing file will be replaced. Type OVERWRITE to allow.");
        if !confirm("OVERWRITE") {
            return Err(io::Error::other("overwrite declined"));
        }
    }
    let purpose = if client == sending {
        Purpose::Upload
    } else {
        Purpose::Download
    };
    let socket = if client {
        TcpStream::connect_timeout(&address, Duration::from_secs(10))?
    } else {
        listen(address)?
    };
    let stop = socket.try_clone()?;
    let mut session = Session::pair_for(socket, client, purpose, approve)?;
    eprintln!("Press Enter to cancel.");
    std::thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let _ = stop.shutdown(Shutdown::Both);
    });
    let size = if sending {
        send(&mut session, &path)?
    } else {
        receive(&mut session, &path, replace)?
    };
    eprintln!("Verified {size} bytes (SHA-256).");
    Ok(())
}

fn send(channel: &mut Session, path: &Path) -> io::Result<u64> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    if size > MAX {
        return Err(io::Error::other("file exceeds 1 GiB"));
    }
    channel.send(&size.to_be_bytes())?;
    let mut left = size;
    let mut hash = Sha256::new();
    let mut buf = vec![0; CHUNK];
    while left > 0 {
        let part = &mut buf[..left.min(CHUNK as u64) as usize];
        file.read_exact(part)?;
        hash.update(&*part);
        channel.send(part)?;
        left -= part.len() as u64;
    }
    if file.read(&mut [0])? != 0 {
        return Err(io::Error::other("file grew during transfer"));
    }
    channel.send(&hash.finalize())?;
    if channel.receive()? != b"saved" {
        return Err(io::Error::other("missing file receipt"));
    }
    Ok(size)
}

fn receive(channel: &mut Session, path: &Path, replace: bool) -> io::Result<u64> {
    let size = u64::from_be_bytes(
        channel
            .receive()?
            .try_into()
            .map_err(|_| io::Error::other("invalid size"))?,
    );
    if size > MAX {
        return Err(io::Error::other("file exceeds 1 GiB"));
    }
    let mut file = NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| io::Error::other("invalid path"))?,
    )?;
    let mut hash = Sha256::new();
    let mut left = size;
    while left > 0 {
        let part = channel.receive()?;
        if part.len() != left.min(CHUNK as u64) as usize {
            return Err(io::Error::other("bad chunk length"));
        }
        file.write_all(&part)?;
        hash.update(&part);
        left -= part.len() as u64;
    }
    if channel.receive()?[..] != hash.finalize()[..] {
        return Err(io::Error::other("checksum mismatch"));
    }
    file.as_file().sync_all()?;
    if replace {
        file.persist(path)
    } else {
        file.persist_noclobber(path)
    }?;
    channel.send(b"saved")?;
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_and_no_clobber() {
        for (len, replace) in [(0, false), (CHUNK * 3 + 7, true), (1, false)] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("测试");
            let dst = dir.path().join("received");
            fs::write(&src, vec![17; len]).unwrap();
            if len > 0 {
                fs::write(&dst, b"old").unwrap();
            }
            let (mut a, mut b) = crate::pair(Purpose::Upload);
            let sender = std::thread::spawn(move || send(&mut a, &src));
            let result = receive(&mut b, &dst, replace);
            drop(b);
            assert_eq!(result.is_ok(), len != 1);
            assert_eq!(sender.join().unwrap().is_ok(), len != 1);
            assert_eq!(
                fs::read(dst).unwrap(),
                if len == 1 {
                    b"old".to_vec()
                } else {
                    vec![17; len]
                }
            );
        }
    }
    #[test]
    fn peer_cannot_select_a_path() {
        let root = tempfile::tempdir().unwrap();
        let allowed = root.path().join("incoming");
        fs::create_dir(&allowed).unwrap();
        let outside = root.path().join("outside");
        fs::write(&outside, b"untouched").unwrap();
        let (mut host, mut client) = crate::pair(Purpose::Upload);
        client.send(br#"{"path":"../outside","size":1}"#).unwrap();
        assert!(receive(&mut host, &allowed.join("local"), false).is_err());
        assert_eq!(fs::read(outside).unwrap(), b"untouched");
        assert_eq!(fs::read_dir(allowed).unwrap().count(), 0);
    }

    #[test]
    fn interrupted_or_corrupt_preserves_original() {
        for size in [2, 1, MAX + 1] {
            let dir = tempfile::tempdir().unwrap();
            let dst = dir.path().join("original");
            fs::write(&dst, b"old").unwrap();
            let (mut a, mut b) = crate::pair(Purpose::Upload);
            a.send(&size.to_be_bytes()).unwrap();
            a.send(b"x").unwrap();
            if size == 1 {
                a.send(&[0; 32]).unwrap();
            }
            drop(a);
            assert!(receive(&mut b, &dst, true).is_err());
            assert_eq!(fs::read(dst).unwrap(), b"old");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }
}
