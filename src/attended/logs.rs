//! A message grant belongs to one resolved window and one non-reusable task id.
use super::*;
use crate::diagnostics::logs::Query;

pub(super) struct Grant {
    id: usize,
    deadline: Instant,
    scope: Value,
    decision: mpsc::SyncSender<bool>,
}

impl Host {
    pub(super) fn logs(&mut self, query: Query) -> Value {
        let sensitive = query.messages;
        let window = match query.resolve() {
            Ok(w) => w,
            Err(err) if err.kind() == io::ErrorKind::Unsupported => {
                return json!({"event":"rejected","reason":"unsupported"});
            }
            Err(_) => return json!({"event":"rejected","reason":"invalid_log_query"}),
        };
        if !sensitive {
            return self
                .tasks
                .start("logs", self.expires, move |cancel| window.run(&cancel));
        }
        if self.grant.is_some() {
            return json!({"event":"rejected","reason":"pending_log_review"});
        }
        let deadline = self.expires.min(Instant::now() + Duration::from_secs(60));
        let scope = window.scope();
        let (decision, rx) = mpsc::sync_channel(1);
        let result = self
            .tasks
            .start("log_messages", self.expires, move |cancel| {
                loop {
                    if cancel() {
                        return Err(io::ErrorKind::Interrupted.into());
                    }
                    if Instant::now() >= deadline {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    match rx.recv_timeout(Duration::from_millis(75)) {
                        Ok(true) if Instant::now() < deadline => return window.run(&cancel),
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        _ => return Err(io::ErrorKind::PermissionDenied.into()),
                    }
                }
            });
        if let Some(id) = result["id"].as_u64() {
            eprintln!(
                "Sensitive log text may reveal personal information. {scope}\nType SHARE {id} for this page only, or denylogs {id} within 60 seconds."
            );
            self.grant = Some(Grant {
                id: id as usize,
                deadline,
                scope,
                decision,
            });
        }
        result
    }

    pub(super) fn log_status(&self) -> Option<Value> {
        self.grant
            .as_ref()
            .map(|g| json!({"id":g.id,"scope":g.scope}))
    }

    pub(super) fn decide_logs(&mut self, line: &str) -> bool {
        let Some(grant) = self.grant.as_ref() else {
            return false;
        };
        let allow = line == format!("SHARE {}", grant.id);
        if !allow && line != format!("denylogs {}", grant.id) {
            return false;
        }
        let _ = grant
            .decision
            .try_send(allow && Instant::now() < grant.deadline);
        self.grant = None;
        true
    }

    pub(super) fn expire_logs(&mut self) -> bool {
        if self
            .grant
            .as_ref()
            .is_some_and(|g| Instant::now() >= g.deadline)
        {
            self.grant = None;
            return true;
        }
        false
    }

    pub(super) fn cancel(&mut self, id: usize) -> bool {
        if self.grant.as_ref().is_some_and(|g| g.id == id) {
            self.grant = None;
        }
        self.tasks.cancel(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_grants_are_scoped_and_revocable() {
        let mut host = Host::new(Duration::from_secs(20), false);
        let request = || parse("logs --hours 1 --messages --limit 2").unwrap();
        assert_eq!(host.handle(request())["id"], 1);
        assert_eq!(host.status()["log_request"]["scope"]["limit"], 2);
        assert_eq!(host.handle(request())["reason"], "pending_log_review");
        assert!(!host.decide_logs("SHARE 2"));
        assert!(host.decide_logs("denylogs 1"));
        assert!(!host.decide_logs("SHARE 1"));
        assert_eq!(host.handle(request())["id"], 2);
        assert!(!host.decide_logs("SHARE 1"));
        host.owner("pause");
        assert!(host.log_status().is_none());
        assert_eq!(host.handle(request())["reason"], "paused");
        assert!(parse("logs --command test").is_none());
        assert!(parse(r#"logs --source "Application Error" --id 1000"#).is_some());
    }
    #[test]
    fn cursor_page_needs_a_fresh_grant() {
        use std::fmt::Write;
        let mut host = Host::new(Duration::from_secs(20), false);
        let mut scope = Query::try_parse_from(["logs", "--messages"])
            .unwrap()
            .resolve()
            .unwrap()
            .scope();
        scope["page"] = json!(2);
        let mut token = format!("{}.", "0".repeat(64));
        for b in scope.to_string().bytes() {
            write!(token, "{b:02x}").unwrap();
        }
        let request = || parse(&format!("logs --messages --cursor {token}")).unwrap();
        assert_eq!(host.handle(request())["id"], 1);
        assert_eq!(host.status()["log_request"]["scope"], scope);
        assert!(host.decide_logs("denylogs 1"));
        assert_eq!(host.handle(request())["id"], 2);
        assert!(!host.decide_logs("SHARE 1"));
        assert!(host.decide_logs("denylogs 2"));
    }
    #[test]
    fn expired_or_cancelled_requests_cannot_be_approved() {
        let mut host = Host::new(Duration::from_secs(20), false);
        let request = || parse("logs --messages").unwrap();
        host.handle(request());
        host.grant.as_mut().unwrap().deadline = Instant::now();
        assert!(host.expire_logs());
        assert!(!host.decide_logs("SHARE 1"));
        host.handle(request());
        assert_eq!(
            host.handle(Request::Cancel { id: 2 })["event"],
            "cancelling"
        );
        assert!(host.grant.is_none());
        assert!(!host.decide_logs("SHARE 2"));
    }
}
