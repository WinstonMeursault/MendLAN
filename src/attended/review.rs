//! Enabling review only opens the inbox. Each line needs a fresh, numbered decision.
use crate::jobs;
use mendlan::approval::validate;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub(super) struct Review {
    pub enabled: bool,
    admin: bool,
    next: u32,
    pending: Option<Proposal>,
}

struct Proposal {
    ticket: u32,
    line: String,
    until: Instant,
    accepted: bool,
}

impl Review {
    pub fn new(admin: bool) -> Self {
        Self {
            enabled: false,
            admin,
            next: 1,
            pending: None,
        }
    }

    pub fn revoke(&mut self) {
        self.enabled = false;
        self.pending = None;
    }

    pub fn status(&self) -> Value {
        let pending = self.pending.as_ref().map(|p| {
            json!({"ticket":p.ticket,"line":p.line,
            "waiting_for":if p.accepted{"operator"}else{"owner"}})
        });
        json!({"enabled":self.enabled,"admin":self.admin,"shell":jobs::local_shell(),"pending":pending})
    }

    pub fn expire(&mut self) -> bool {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| Instant::now() >= p.until)
        {
            self.pending = None;
            return true;
        }
        false
    }

    pub fn propose(&mut self, line: String) -> Value {
        if !self.enabled {
            return json!({"event":"rejected","reason":"read_only"});
        }
        if self.pending.is_some() {
            return json!({"event":"rejected","reason":"pending_review"});
        }
        if validate(&line).is_err() {
            return json!({"event":"rejected","reason":"invalid_line"});
        }
        let ticket = self.next;
        self.next += 1;
        let keyword = if self.admin { "RUN ADMIN" } else { "RUN" };
        eprintln!(
            "Proposal {ticket} for {}. May change or delete data. Output goes to the operator.\n>>> {line}\nType {keyword} {ticket} or deny {ticket} within 60 seconds.",
            jobs::local_shell()
        );
        self.pending = Some(Proposal {
            ticket,
            line,
            until: Instant::now() + Duration::from_secs(60),
            accepted: false,
        });
        json!({"event":"proposed","ticket":ticket})
    }

    pub fn owner(&mut self, line: &str) -> bool {
        let Some(p) = self.pending.as_mut() else {
            return false;
        };
        if line == format!("deny {}", p.ticket) {
            self.pending = None;
            return true;
        }
        let keyword = if self.admin { "RUN ADMIN" } else { "RUN" };
        if p.accepted || Instant::now() >= p.until || line != format!("{keyword} {}", p.ticket) {
            return false;
        }
        p.accepted = true;
        p.until = Instant::now() + Duration::from_secs(60);
        true
    }

    pub fn confirm(&mut self, ticket: u32, admin: bool) -> Option<String> {
        let p = self.pending.as_ref()?;
        if !self.enabled
            || self.admin != admin
            || !p.accepted
            || p.ticket != ticket
            || Instant::now() >= p.until
        {
            return None;
        }
        self.pending.take().map(|p| p.line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dual_consent_is_single_use_and_cannot_cross_tickets() {
        let mut review = Review::new(true);
        assert_eq!(review.propose("echo ok".into())["reason"], "read_only");
        review.enabled = true;
        assert_eq!(review.propose("echo ok".into())["ticket"], 1);
        assert!(review.confirm(1, true).is_none());
        assert!(!review.owner("RUN 1"));
        assert!(review.owner("RUN ADMIN 1"));
        assert!(review.confirm(1, false).is_none());
        assert!(review.confirm(2, true).is_none());
        assert_eq!(review.confirm(1, true).unwrap(), "echo ok");
        assert!(review.confirm(1, true).is_none());
        review.propose("echo two".into());
        assert!(!review.owner("RUN ADMIN 1"));
        assert!(review.owner("deny 2"));
        assert!(review.confirm(2, true).is_none());
    }
    #[test]
    fn expired_or_revoked_cannot_start() {
        let mut review = Review::new(false);
        review.enabled = true;
        review.propose("echo noop".into());
        assert!(review.owner("RUN 1"));
        review.pending.as_mut().unwrap().until = Instant::now();
        assert!(review.confirm(1, false).is_none());
        assert!(review.expire());
        review.propose("echo noop".into());
        assert!(review.owner("RUN 2"));
        review.revoke();
        review.enabled = true;
        assert!(review.confirm(2, false).is_none());
    }
}
