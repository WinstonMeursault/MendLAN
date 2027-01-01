//! A single local-only pipe with an explicit user SID ACL, never the default pipe ACL.
use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::*,
    Storage::FileSystem::*,
    System::{Pipes::*, Threading::*},
};

fn path(id: &str) -> String {
    format!(r"\\.\pipe\mendlan-{id}")
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

// TOKEN_USER plus space for its variable-length SID. Keep storage in place
// while the TOKEN_USER pointer refers to the buffer.
fn user(process: HANDLE, buf: &mut [u64; 32]) -> io::Result<PSID> {
    let mut token = null_mut();
    // SAFETY: the caller owns the process handle, and the token is closed by OwnedHandle.
    unsafe {
        check(OpenProcessToken(process, TOKEN_QUERY, &mut token))?;
        let token = OwnedHandle::from_raw_handle(token);
        let ptr = buf.as_mut_ptr().cast();
        check(GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            ptr,
            size_of_val(buf) as u32,
            &mut 0,
        ))?;
        Ok((*ptr.cast::<TOKEN_USER>()).User.Sid)
    }
}

pub fn connect(id: &str) -> io::Result<File> {
    let path = path(id);
    let open = || {
        OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(&path)
    };
    let pipe = match open() {
        Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
            let name: Vec<_> = path.encode_utf16().chain([0]).collect();
            check(unsafe { WaitNamedPipeW(name.as_ptr(), 2000) })?;
            open()?
        }
        other => other?,
    };
    // SAFETY: both SID buffers and the pipe and process handles outlive EqualSid.
    unsafe {
        let mut pid = 0;
        check(GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid))?;
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = OwnedHandle::from_raw_handle(raw);
        let (mut own, mut peer) = ([0; 32], [0; 32]);
        if EqualSid(
            user(GetCurrentProcess(), &mut own)?,
            user(process.as_raw_handle(), &mut peer)?,
        ) == 0
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(pipe)
}

pub fn listen(id: &str, tx: super::Sender) -> io::Result<std::thread::JoinHandle<()>> {
    let name: Vec<_> = path(id).encode_utf16().chain([0]).collect();
    // SAFETY: ACL and descriptor storage remains valid through CreateNamedPipeW.
    let mut pipe = unsafe {
        let mut buf = [0; 32];
        let sid = user(GetCurrentProcess(), &mut buf)?;
        let mut storage = [0u64; 64];
        let acl = storage.as_mut_ptr().cast();
        check(InitializeAcl(
            acl,
            size_of_val(&storage) as u32,
            ACL_REVISION,
        ))?;
        check(AddAccessAllowedAce(acl, ACL_REVISION, GENERIC_ALL, sid))?;
        let mut descriptor: SECURITY_DESCRIPTOR = std::mem::zeroed();
        let sd = (&mut descriptor as *mut SECURITY_DESCRIPTOR).cast();
        check(InitializeSecurityDescriptor(sd, 1))?;
        check(SetSecurityDescriptorDacl(sd, 1, acl, 0))?;
        let attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let raw = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            4096,
            0,
            &attrs,
        );
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        File::from_raw_handle(raw)
    };
    Ok(std::thread::spawn(move || {
        loop {
            let handle = pipe.as_raw_handle();
            // SAFETY: this thread owns the synchronous pipe for its entire lifetime.
            let connected = unsafe { ConnectNamedPipe(handle, null_mut()) } != 0
                || io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32);
            if connected {
                let _ = super::serve(&mut pipe, &tx);
            }
            unsafe {
                DisconnectNamedPipe(handle);
            }
        }
    }))
}
