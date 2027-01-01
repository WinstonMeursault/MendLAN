//! Local socket names locate sessions. Kernel credentials authorize both endpoints.
use std::{
    fs, io,
    os::{
        fd::AsRawFd,
        unix::{
            fs::PermissionsExt,
            net::{UnixListener, UnixStream},
        },
    },
    time::Duration,
};

pub struct Guard(String);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn path(id: &str) -> String {
    format!("/tmp/mendlan-{id}.sock")
}

fn verify(stream: &UnixStream) -> io::Result<()> {
    let fd = stream.as_raw_fd();
    // SAFETY: the socket stays open and output pointers refer to live, sized values.
    #[cfg(target_os = "macos")]
    let uid = unsafe {
        let (mut uid, mut gid) = (0, 0);
        if libc::getpeereid(fd, &mut uid, &mut gid) != 0 {
            return Err(io::Error::last_os_error());
        }
        uid
    };
    #[cfg(target_os = "linux")]
    let uid = unsafe {
        let mut cred: libc::ucred = std::mem::zeroed();
        let mut len = size_of::<libc::ucred>() as libc::socklen_t;
        if libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        ) != 0
        {
            return Err(io::Error::last_os_error());
        }
        cred.uid
    };
    if uid != unsafe { libc::geteuid() } {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    stream.set_read_timeout(Some(Duration::from_secs(12)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))
}

pub fn connect(id: &str) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(path(id))?;
    verify(&stream)?;
    Ok(stream)
}

pub fn listen(id: &str, tx: super::Sender) -> io::Result<Guard> {
    let name = path(id);
    let server = UnixListener::bind(&name)?;
    let guard = Guard(name);
    fs::set_permissions(&guard.0, fs::Permissions::from_mode(0o600))?;
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            if verify(&stream).is_ok() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = super::serve(&mut stream, &tx);
            }
        }
    });
    Ok(guard)
}
