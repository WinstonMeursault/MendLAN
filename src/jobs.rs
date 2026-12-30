use crate::{approve, confirm, listen};
use mendlan::{
    approval::{ApprovedCommand, propose},
    session::{Purpose, Session},
};
use process_wrap::std::{CommandWrap, KillOnDrop};
use std::{
    io::{self, IsTerminal, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn review(line: &str) -> bool {
    eprintln!(
        "One PowerShell command, running with the owner's current privileges.\nThis can change or delete data. Review the entire line:\n>>> {line}\nType RUN within 60 seconds to approve this command only."
    );
    confirm("RUN")
}

fn cancel_on_enter(socket: TcpStream) {
    eprintln!("Running. Press Enter to cancel.");
    thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let _ = socket.shutdown(Shutdown::Both);
    });
}

pub fn host(address: SocketAddr, timeout: u64) -> io::Result<()> {
    if !cfg!(windows) {
        return Err(io::Error::other("maintenance host requires Windows"));
    }
    let socket = listen(address)?;
    eprintln!("Review one command after pairing. Limit: {timeout} seconds.");
    let mut session = Session::pair_for(socket.try_clone()?, false, Purpose::Command, approve)?;
    let line = ApprovedCommand::review(&mut session, review)?.into_line();
    let root =
        std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("missing SystemRoot"))?;
    let mut command = Command::new(
        std::path::PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &format!("[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); {line}"),
    ]);
    cancel_on_enter(socket.try_clone()?);
    let code = run(&mut session, &socket, command, Duration::from_secs(timeout))?;
    eprintln!("PowerShell exit code: {code}");
    Ok(())
}

fn pipe(mut input: impl Read + Send + 'static, tag: u8, tx: mpsc::SyncSender<io::Result<Vec<u8>>>) {
    thread::spawn(move || {
        loop {
            let mut bytes = vec![tag; 8193];
            match input.read(&mut bytes[1..]) {
                Ok(0) => break,
                Ok(n) => bytes.truncate(n + 1),
                Err(e) => {
                    let _ = tx.send(Err(e));
                    break;
                }
            }
            if tx.send(Ok(bytes)).is_err() {
                break;
            }
        }
    });
}

fn run(
    session: &mut Session,
    socket: &TcpStream,
    mut command: Command,
    limit: Duration,
) -> io::Result<i32> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut cmd = CommandWrap::from(command);
    #[cfg(windows)]
    cmd.wrap(process_wrap::std::JobObject);
    #[cfg(unix)]
    cmd.wrap(process_wrap::std::ProcessGroup::leader());
    let mut child = cmd.wrap(KillOnDrop).spawn()?;
    let (tx, rx) = mpsc::sync_channel(8);
    pipe(child.stdout().take().unwrap(), 1, tx.clone());
    pipe(child.stderr().take().unwrap(), 2, tx);
    let start = Instant::now();
    let mut heartbeat = start;
    socket.set_write_timeout(Some(Duration::from_secs(10)))?;
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    loop {
        if start.elapsed() >= limit {
            child.kill()?;
            session.send(b"timeout")?;
            return Err(io::Error::new(io::ErrorKind::TimedOut, "command timed out"));
        }
        socket.set_nonblocking(true)?;
        let live = matches!(socket.peek(&mut [0]),Err(e) if e.kind()==io::ErrorKind::WouldBlock);
        socket.set_nonblocking(false)?;
        if !live {
            return Err(io::Error::other("cancelled or disconnected"));
        }
        if heartbeat.elapsed() >= Duration::from_secs(3) {
            session.send(b"ping")?;
            if session.receive()? != b"pong" {
                return Err(io::Error::other("missing heartbeat"));
            }
            heartbeat = Instant::now();
        }
        match rx.recv_timeout(Duration::from_millis(75)) {
            Ok(data) => session.send(&data?)?,
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(status) = child.try_wait()? {
                    let code = status.code().unwrap_or(1);
                    let mut frame = vec![3];
                    frame.extend(code.to_be_bytes());
                    session.send(&frame)?;
                    if session.receive()? != b"received" {
                        return Err(io::Error::other("missing exit receipt"));
                    }
                    return Ok(code);
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn output(mut stream: impl Write + IsTerminal, data: &[u8]) -> io::Result<()> {
    if stream.is_terminal() {
        let safe: Vec<_> = data
            .iter()
            .copied()
            .filter(|b| matches!(b,b'\t'|b'\n'|32..=126|128..=255))
            .collect();
        stream.write_all(&safe)?;
    } else {
        stream.write_all(data)?;
    }
    stream.flush()
}

pub fn request(address: SocketAddr, line: &str) -> io::Result<i32> {
    let socket = TcpStream::connect_timeout(&address, Duration::from_secs(10))?;
    let mut session = Session::pair_for(socket.try_clone()?, true, Purpose::Command, approve)?;
    propose(&mut session, line, review)?;
    cancel_on_enter(socket);
    loop {
        let frame = session.receive()?;
        match frame.as_slice() {
            b"ping" => session.send(b"pong")?,
            b"timeout" => return Err(io::Error::new(io::ErrorKind::TimedOut, "remote timeout")),
            [1, bytes @ ..] => output(io::stdout(), bytes)?,
            [2, bytes @ ..] => output(io::stderr(), bytes)?,
            [3, a, b, c, d] => {
                let code = i32::from_be_bytes([*a, *b, *c, *d]);
                session.send(b"received")?;
                eprintln!("PowerShell exit code: {code}");
                return Ok(code);
            }
            _ => return Err(io::Error::other("invalid output frame")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn launch(slow: bool, limit: Duration) -> (Session, thread::JoinHandle<io::Result<i32>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let task = thread::spawn(move || {
            let socket = listener.accept().unwrap().0;
            let mut host =
                Session::pair_for(socket.try_clone().unwrap(), false, Purpose::Command, |_| {
                    true
                })
                .unwrap();
            #[cfg(windows)]
            let mut command = Command::new("powershell.exe");
            #[cfg(windows)]
            command.args([
                "-NoProfile",
                "-Command",
                if slow {
                    "Write-Output ready; Start-Sleep 30"
                } else {
                    "Write-Output hello; [Console]::Error.WriteLine('problem'); exit 7"
                },
            ]);
            #[cfg(unix)]
            let mut command = Command::new("sh");
            #[cfg(unix)]
            command.args([
                "-c",
                if slow {
                    "echo ready; sleep 30"
                } else {
                    "echo hello; echo problem >&2; exit 7"
                },
            ]);
            run(&mut host, &socket, command, limit)
        });
        (
            Session::pair_for(
                TcpStream::connect(address).unwrap(),
                true,
                Purpose::Command,
                |_| true,
            )
            .unwrap(),
            task,
        )
    }
    #[test]
    fn separate_streams_and_status() {
        let (mut peer, task) = launch(false, Duration::from_secs(20));
        let mut streams = [vec![], vec![]];
        loop {
            let frame = peer.receive().unwrap();
            match frame.as_slice() {
                b"ping" => peer.send(b"pong").unwrap(),
                [3, 0, 0, 0, 7] => {
                    peer.send(b"received").unwrap();
                    break;
                }
                [tag @ 1..=2, data @ ..] => streams[usize::from(*tag) - 1].extend_from_slice(data),
                _ => panic!("unexpected frame"),
            }
        }
        assert_eq!(task.join().unwrap().unwrap(), 7);
        assert!(streams[0].starts_with(b"hello"));
        assert!(streams[1].starts_with(b"problem"));
    }
    #[test]
    fn timeout_and_disconnect() {
        let (mut peer, task) = launch(true, Duration::from_millis(200));
        while peer.receive().unwrap() != b"timeout" {}
        assert_eq!(
            task.join().unwrap().unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        let (mut peer, task) = launch(true, Duration::from_secs(20));
        loop {
            let frame = peer.receive().unwrap();
            if frame == b"ping" {
                peer.send(b"pong").unwrap();
            } else {
                assert_eq!(frame[0], 1);
                break;
            }
        }
        let start = Instant::now();
        drop(peer);
        assert!(task.join().unwrap().is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
