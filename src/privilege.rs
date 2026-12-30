//! Elevation belongs to the owner at launch. Never accept credentials from the network.
use std::{io, process::Command};

#[cfg(unix)]
pub fn elevated() -> io::Result<bool> {
    let result = Command::new("/usr/bin/id").arg("-u").output()?;
    if !result.status.success() {
        return Err(io::Error::other("cannot determine effective user"));
    }
    let uid = String::from_utf8_lossy(&result.stdout)
        .trim()
        .parse::<u32>()
        .map_err(io::Error::other)?;
    Ok(uid == 0)
}

#[cfg(windows)]
pub fn powershell() -> io::Result<Command> {
    let root =
        std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("missing SystemRoot"))?;
    // WOW64 redirects System32 to the 32-bit shell, which changes the diagnostic view.
    let dir = if cfg!(target_arch = "x86") && std::env::var_os("PROCESSOR_ARCHITEW6432").is_some() {
        "Sysnative"
    } else {
        "System32"
    };
    let mut ps = Command::new(
        std::path::PathBuf::from(root)
            .join(dir)
            .join(r"WindowsPowerShell\v1.0\powershell.exe"),
    );
    ps.args(["-NoProfile", "-NonInteractive", "-Command"]);
    Ok(ps)
}

#[cfg(windows)]
pub fn elevated() -> io::Result<bool> {
    let status=powershell()?.arg("if (([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {exit 0} else {exit 3}").status()?;
    match status.code() {
        Some(0) => Ok(true),
        Some(3) => Ok(false),
        _ => Err(io::Error::other(
            "cannot determine Windows token privileges",
        )),
    }
}

pub fn check(required: bool, admin: bool) -> io::Result<()> {
    if required && !admin {
        let message = if cfg!(windows) {
            "owner must restart locally using Run as administrator (UAC)"
        } else {
            "owner must restart locally with sudo; macOS privacy restrictions still apply"
        };
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, message));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn privilege_gate() {
        assert_eq!(
            check(true, false).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(check(false, false).is_ok() && check(true, true).is_ok());
        elevated().unwrap();
    }
}
