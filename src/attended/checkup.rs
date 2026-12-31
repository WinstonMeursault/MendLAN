//! Operator-side queue. Only fixed read-only requests go over the existing protocol.
use super::*;
use std::collections::{BTreeSet, VecDeque};

#[derive(Default)]
pub(super) struct Checkup {
    pending: VecDeque<&'static str>,
    active: BTreeSet<usize>,
    running: BTreeSet<usize>,
    stopping: VecDeque<usize>,
    paused: bool,
    total: usize,
    limited: usize,
    cancelled: bool,
    sent: bool,
}

impl Checkup {
    pub fn input(&mut self, line: &str) -> Option<Request> {
        match line.trim() {
            "checkup" if self.total == 0 && !self.paused => {
                self.pending = [
                    "system",
                    "hardware",
                    "disk",
                    "battery",
                    "performance",
                    "drivers",
                    "crash",
                    "network",
                    "diagnose 24",
                ]
                .into();
                self.total = self.pending.len();
                println!("{}", json!({"event":"checkup_started","total":self.total}));
            }
            "cancel checkup" if self.total > 0 => {
                self.cancelled = true;
                self.limited += self.pending.len();
                self.pending.clear();
                self.stopping = self.active.iter().copied().collect();
                if self.active.is_empty() {
                    println!("{}", self.progress());
                }
            }
            "checkup" | "cancel checkup" => println!(
                "{}",
                json!({"event":"rejected","reason":if self.paused{"paused"}else if self.total==0{"not_running"}else{"busy"}})
            ),
            _ => return parse(line),
        }
        Some(Request::Poll)
    }

    pub fn next(&mut self) -> Request {
        if let Some(id) = self.stopping.pop_front() {
            return Request::Cancel { id };
        }
        if !self.paused
            && self.running.len() < 2
            && let Some(line) = self.pending.front()
        {
            self.sent = true;
            return parse(line).expect("fixed checkup step");
        }
        Request::Poll
    }

    pub fn observe(&mut self, event: &Value) -> Option<Value> {
        let id = event["id"].as_u64().unwrap_or_default() as usize;
        match event["event"].as_str()? {
            "started" if (1..=tasks::LIMIT).contains(&id) => {
                self.running.insert(id);
            }
            "completed" | "failed" | "cancelled" => {
                self.running.remove(&id);
            }
            _ => (),
        }
        match event["event"].as_str()? {
            "status" => {
                self.paused = event["paused"] == true;
                return None;
            }
            "started" if self.sent && (1..=tasks::LIMIT).contains(&id) => {
                self.sent = false;
                self.active.insert(id);
                self.pending.pop_front();
            }
            "rejected" if self.sent => {
                self.sent = false;
                if event["reason"] == "busy" || event["reason"] == "paused" {
                    return None;
                }
                self.pending.pop_front();
                self.limited += 1;
            }
            "completed" | "failed" | "cancelled" if self.active.remove(&id) => {
                self.stopping.retain(|x| *x != id);
                let r = &event["result"];
                if event["event"] != "completed"
                    || !r["issue"].is_null()
                    || r["issues"].as_array().is_some_and(|a| !a.is_empty())
                    || r["truncated"] == true
                {
                    self.limited += 1;
                }
            }
            _ => return None,
        }
        Some(self.progress())
    }

    fn progress(&mut self) -> Value {
        let finished = self.total - self.active.len() - self.pending.len();
        let done = finished == self.total;
        let event = json!({"event":if done{"checkup_finished"}else{"checkup_progress"},"total":self.total,"finished":finished,"limited":self.limited,"cancelled":self.cancelled});
        if done {
            self.total = 0;
            self.limited = 0;
            self.cancelled = false;
        }
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limited_checks_pause_resume_and_cancel() {
        let mut q = Checkup::default();
        q.input("checkup");
        for i in 1..=2 {
            assert!(matches!(q.next(), Request::Inspect { .. }));
            q.observe(&json!({"event":"started","id":i}));
        }
        assert!(matches!(q.next(), Request::Poll));
        q.observe(&json!({"event":"status","paused":true}));
        q.observe(&json!({"event":"failed","id":1,"reason":"timeout"}));
        q.observe(&json!({"event":"cancelled","id":2}));
        assert!(matches!(q.next(), Request::Poll));
        q.observe(&json!({"event":"status","paused":false}));
        for (id, r) in [
            (3, json!({"issues":["smart_unavailable"]})),
            (4, json!({"issue":"no_data"})),
        ] {
            assert!(matches!(q.next(), Request::Inspect { .. }));
            q.observe(&json!({"event":"started","id":id}));
            let progress = q
                .observe(&json!({"event":"completed","id":id,"result":r}))
                .unwrap();
            assert_eq!(progress["limited"], id);
        }
        q.next();
        q.observe(&json!({"event":"started","id":5}));
        q.input("cancel checkup");
        assert!(matches!(q.next(), Request::Cancel { id: 5 }));
        let done = q.observe(&json!({"event":"cancelled","id":5})).unwrap();
        assert_eq!(done["event"], "checkup_finished");
        assert_eq!(done["cancelled"], true);
        assert!(matches!(q.next(), Request::Poll));
    }
}
