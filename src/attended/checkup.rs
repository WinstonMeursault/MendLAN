//! Operator-side queue. Only fixed read-only requests go over the existing protocol.
use super::*;
use std::collections::{BTreeSet, VecDeque};

#[derive(Default)]
pub(super) struct Checkup {
    focus: &'static str,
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
    pub fn active(&self) -> bool {
        self.total > 0
    }
    pub fn input(&mut self, line: &str) -> Option<Request> {
        let line = line.trim();
        if line == "checkup" || line.starts_with("checkup ") {
            let (focus, steps): (&str, &[&str]) = match line {
                "checkup" => (
                    "basic",
                    &[
                        "system",
                        "hardware",
                        "disk",
                        "battery",
                        "performance",
                        "drivers",
                        "crash",
                        "network",
                        "diagnose 24",
                    ],
                ),
                "checkup crash" => ("crash", &["crash", "diagnose 72", "drivers"]),
                "checkup gpu" => ("gpu", &["hardware", "drivers", "diagnose 48"]),
                "checkup slow" => ("slow", &["performance", "disk", "hardware"]),
                "checkup battery" => ("battery", &["battery", "performance"]),
                "checkup disk" => ("disk", &["disk", "diagnose 72"]),
                "checkup network" => ("network", &["network", "drivers"]),
                "checkup app" => (
                    "app",
                    &[
                        "logs --channel application --hours 24 --level info --id 1000,1001,1002 --limit 20",
                        "crash",
                        "performance",
                    ],
                ),
                _ => return None,
            };
            if self.total != 0 || self.paused {
                println!(
                    "{}",
                    json!({"event":"rejected","reason":if self.paused{"paused"}else{"busy"}})
                );
            } else {
                self.focus = focus;
                self.pending.extend(steps.iter().copied());
                self.total = self.pending.len();
                println!(
                    "{}",
                    json!({"event":"checkup_started","focus":focus,"total":self.total})
                );
            }
            return Some(Request::Poll);
        }
        match line {
            "cancel checkup" if self.total > 0 => {
                self.cancelled = true;
                self.limited += self.pending.len();
                self.pending.clear();
                self.stopping = self.active.iter().copied().collect();
                if self.active.is_empty() {
                    println!("{}", self.progress());
                }
            }
            "cancel checkup" => println!(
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

    pub fn focus(&self, event: &Value) -> Option<&'static str> {
        let id = event["id"].as_u64()? as usize;
        self.active.contains(&id).then_some(self.focus)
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
        let mut progress = self.progress();
        if event["event"] == "completed" {
            progress["id"] = json!(id);
            progress["guidance"] = json!(diagnostics::advice::assess(
                event["kind"].as_str().unwrap_or_default(),
                &event["result"]
            ));
        }
        Some(progress)
    }

    fn progress(&mut self) -> Value {
        let finished = self.total - self.active.len() - self.pending.len();
        let done = finished == self.total;
        let event = json!({"event":if done{"checkup_finished"}else{"checkup_progress"},"focus":self.focus,"total":self.total,"finished":finished,"limited":self.limited,"cancelled":self.cancelled});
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
    fn plans_only_use_read_only_steps() {
        for focus in ["crash", "gpu", "slow", "battery", "disk", "network", "app"] {
            let mut q = Checkup::default();
            q.input(&format!("checkup {focus}")).unwrap();
            assert_eq!(q.focus, focus);
            for line in q.pending {
                match parse(line).unwrap() {
                    Request::Inspect { .. } | Request::Diagnose { .. } => (),
                    Request::Logs { query } => assert!(!query.messages),
                    _ => panic!("unexpected request"),
                }
            }
        }
        assert!(Checkup::default().input("checkup exec").is_none());
    }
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
