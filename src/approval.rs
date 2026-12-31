//! A maintenance handshake does not by itself grant permission to execute.
use crate::session::Session;
use std::io;

pub struct ApprovedCommand(String);

pub fn validate(text: &str) -> io::Result<()> {
    // Avoid control sequences, hidden formatting and bidirectional overrides
    // in the local review prompt. This is not a shell safety classifier.
    if text.trim().is_empty()
        || text.len() > 1024
        || !text.chars().all(|c| matches!(c,' '..='~'|'一'..='鿿'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected one visible command line (ASCII or basic CJK, up to 1024 bytes)",
        ));
    }
    Ok(())
}

impl ApprovedCommand {
    pub fn review(session: &mut Session, allow: impl FnOnce(&str) -> bool) -> io::Result<Self> {
        let text = String::from_utf8(session.receive()?)
            .map_err(|_| io::Error::other("invalid command text"))?;
        validate(&text)?;
        if !allow(&text) {
            session.send(b"declined")?;
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        session.send(b"ready")?;
        if session.receive()? != b"start" {
            return Err(io::Error::other("operator did not confirm"));
        }
        Ok(Self(text))
    }
    pub fn into_line(self) -> String {
        self.0
    }
}

pub fn propose(
    session: &mut Session,
    text: &str,
    allow: impl FnOnce(&str) -> bool,
) -> io::Result<()> {
    validate(text)?;
    session.send(text.as_bytes())?;
    if session.receive()? != b"ready" || !allow(text) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    session.send(b"start")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_visible_lines() {
        for text in [
            "",
            "  ",
            "echo\nmore",
            "a\rb",
            "\u{1b}[2J",
            "\u{202e}",
            "\0",
            &"x".repeat(1025),
        ] {
            assert!(validate(text).is_err());
        }
        assert!(validate("Write-Output '测试'").is_ok());
    }
}
