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

// Never display peer-supplied terminal labels directly.
fn context(frame: &[u8]) -> io::Result<(&'static str, bool)> {
    match frame {
        [platform, admin @ 0..=1] => {
            let shell = match platform {
                1 => "Windows PowerShell",
                2 => "macOS /bin/sh",
                3 => "Linux /bin/sh",
                _ => return Err(io::Error::other("unsupported task platform")),
            };
            Ok((shell, *admin == 1))
        }
        _ => Err(io::Error::other("invalid task context")),
    }
}

fn review(line: &str, shell: &str, admin: bool) -> bool {
    let (level, word) = if admin {
        ("ADMINISTRATOR / ROOT", "RUN ADMIN")
    } else {
        ("standard user", "RUN")
    };
    eprintln!(
        "One {shell} command as {level}.\nThis can change or delete data. Review the entire line:\n>>> {line}\nType {word} within 60 seconds to approve this command only."
    );
    confirm(word)
}

#[cfg(windows)]
fn native_command(line: &str) -> io::Result<Command> {
    let mut command = crate::privilege::powershell()?;
    command.arg(format!(
        "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); {line}"
    ));
    Ok(command)
}

#[cfg(unix)]
fn native_command(line: &str) -> io::Result<Command> {
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", line])
        .env_remove("ENV")
        .env_remove("BASH_ENV");
    Ok(command)
}

fn cancel_on_enter(socket: TcpStream) {
    eprintln!("Running. Press Enter to cancel.");
    thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let _ = socket.shutdown(Shutdown::Both);
    });
}

fn local_platform() -> u8 {
    if cfg!(windows) {
        1
    } else if cfg!(target_os = "macos") {
        2
    } else {
        3
    }
}

pub(crate) fn local_shell() -> &'static str {
    context(&[local_platform(), 0]).unwrap().0
}

pub fn host(address: SocketAddr, timeout: u64, admin: bool) -> io::Result<()> {
    let socket = listen(address)?;
    eprintln!("Review one command after pairing. Limit: {timeout} seconds.");
    let mut session = Session::pair_for(socket.try_clone()?, false, Purpose::Command, approve)?;
    let platform = local_platform();
    let frame = [platform, u8::from(admin)];
    let (shell, _) = context(&frame)?;
    session.send(&frame)?;
    let line =
        ApprovedCommand::review(&mut session, |line| review(line, shell, admin))?.into_line();
    let command = native_command(&line)?;
    cancel_on_enter(socket.try_clone()?);
    let code = run(&mut session, &socket, command, Duration::from_secs(timeout))?;
    eprintln!("{shell} exit code: {code}");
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

type JobOutput = mpsc::Receiver<io::Result<Vec<u8>>>;

fn spawn(
    mut command: Command,
) -> io::Result<(Box<dyn process_wrap::std::ChildWrapper>, JobOutput)> {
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
    Ok((child, rx))
}

// Session results stay small enough for two simultaneous completions in a Noise frame.
// Continue draining both pipes after truncation so verbose commands cannot block.
pub(crate) fn attended(line: &str, cancel: &dyn Fn() -> bool) -> io::Result<serde_json::Value> {
    const CAP: usize = 2048;
    if cancel() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let (mut child, rx) = spawn(native_command(line)?)?;
    let mut output = [Vec::new(), Vec::new()];
    let mut truncated = false;
    loop {
        if cancel() {
            child.kill()?;
            return Err(io::ErrorKind::Interrupted.into());
        }
        match rx.recv_timeout(Duration::from_millis(75)) {
            Ok(frame) => {
                let data = frame?;
                let buf = &mut output[usize::from(data[0] - 1)];
                let n = (data.len() - 1).min(CAP - buf.len());
                truncated |= n < data.len() - 1;
                buf.extend_from_slice(&data[1..1 + n]);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(status) = child.try_wait()? {
                    return Ok(serde_json::json!({"exit_code":status.code().unwrap_or(1),
                        "stdout":String::from_utf8_lossy(&output[0]),
                        "stderr":String::from_utf8_lossy(&output[1]),"truncated":truncated}));
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn run(
    session: &mut Session,
    socket: &TcpStream,
    command: Command,
    limit: Duration,
) -> io::Result<i32> {
    let (mut child, rx) = spawn(command)?;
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
    let (shell, admin) = context(&session.receive()?)?;
    propose(&mut session, line, |line| review(line, shell, admin))?;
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
                eprintln!("{shell} exit code: {code}");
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

    #[test]
    fn task_context_is_closed() {
        assert_eq!(context(&[1, 1]).unwrap(), ("Windows PowerShell", true));
        assert_eq!(context(&[2, 0]).unwrap(), ("macOS /bin/sh", false));
        assert_eq!(context(&[3, 0]).unwrap(), ("Linux /bin/sh", false));
        for frame in [&[4, 0][..], &[1, 2], &[1], b"trigger"] {
            assert!(context(frame).is_err());
        }
    }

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
            let command = if slow {
                let mut cmd = Command::new("powershell.exe");
                cmd.args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Write-Output ready; Start-Sleep 30",
                ]);
                cmd
            } else {
                // Exercise the pipes and exit status independently of PowerShell cold starts.
                // tests/loopback.py covers the native PowerShell path.
                use std::os::windows::process::CommandExt;
                let mut cmd = Command::new("cmd.exe");
                cmd.args(["/d", "/c"])
                    .raw_arg("echo hello&echo problem 1>&2&exit /b 7");
                cmd
            };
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
                b"timeout" => panic!(
                    "stream fixture exceeded 20 s before exit, stdout={} bytes, stderr={} bytes",
                    streams[0].len(),
                    streams[1].len()
                ),
                [3, a, b, c, d] => panic!(
                    "expected exit 7, got {}",
                    i32::from_be_bytes([*a, *b, *c, *d])
                ),
                _ => panic!(
                    "unexpected stream frame tag {:?}, length {}",
                    frame.first(),
                    frame.len()
                ),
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
