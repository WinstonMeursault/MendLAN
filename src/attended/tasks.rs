use serde_json::{Value, json};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Instant,
};

pub(super) const LIMIT: usize = 32;
const ACTIVE: usize = 2;

struct Task {
    kind: &'static str,
    state: &'static str,
    reason: Option<&'static str>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<io::Result<Value>>>,
}

#[derive(Default)]
pub(super) struct Tasks(Vec<Task>);

impl Tasks {
    pub fn start(
        &mut self,
        kind: &'static str,
        deadline: Instant,
        work: impl FnOnce(&dyn Fn() -> bool) -> io::Result<Value> + Send + 'static,
    ) -> Value {
        if self.0.len() >= LIMIT {
            return json!({"event":"rejected","reason":"session_limit"});
        }
        if self.0.iter().filter(|t| t.worker.is_some()).count() >= ACTIVE {
            return json!({"event":"rejected","reason":"busy"});
        }
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let worker = thread::spawn(move || {
            work(&|| flag.load(Ordering::Acquire) || Instant::now() >= deadline)
        });
        self.0.push(Task {
            kind,
            state: "running",
            reason: None,
            stop,
            worker: Some(worker),
        });
        json!({"event":"started","id":self.0.len(),"kind":kind})
    }

    pub fn status(&self) -> Vec<Value> {
        self.0
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut row = json!({"id":i+1,"kind":t.kind,"state":t.state});
                if let Some(reason) = t.reason {
                    row["reason"] = json!(reason);
                }
                row
            })
            .collect()
    }

    pub fn cancel(&mut self, id: usize) -> bool {
        let Some(task) = id.checked_sub(1).and_then(|index| self.0.get_mut(index)) else {
            return false;
        };
        if task.state != "running" {
            return false;
        }
        task.state = "cancelling";
        task.stop.store(true, Ordering::Release);
        true
    }

    pub fn cancel_commands(&mut self) {
        for id in 1..=self.0.len() {
            if matches!(self.0[id - 1].kind, "command" | "log_messages") {
                self.cancel(id);
            }
        }
    }

    pub fn cancel_all(&mut self) {
        for id in 1..=self.0.len() {
            self.cancel(id);
        }
    }

    pub fn drain_cancelled(&mut self, events: &mut Vec<Value>) {
        self.collect(events, true)
    }

    pub fn drain(&mut self, events: &mut Vec<Value>) {
        self.collect(events, false)
    }

    fn collect(&mut self, events: &mut Vec<Value>, cancelled_only: bool) {
        for (index, task) in self.0.iter_mut().enumerate() {
            if cancelled_only && task.state != "cancelling" {
                continue;
            }
            if !task.worker.as_ref().is_some_and(|w| w.is_finished()) {
                continue;
            }
            let result = task.worker.take().unwrap().join();
            let data = if task.stop.load(Ordering::Acquire) {
                task.state = "cancelled";
                Value::Null
            } else if let Ok(Ok(value)) = result {
                task.state = "completed";
                value
            } else {
                task.state = "failed";
                task.reason = Some(match result {
                    Ok(Err(e)) => crate::diagnostics::inspect::reason(&e),
                    _ => "worker_failed",
                });
                Value::Null
            };
            let id = index + 1;
            eprintln!("Task {id}: {}", task.state);
            let mut event = json!({"event":task.state,"kind":task.kind,"id":id,"result":data});
            if let Some(reason) = task.reason {
                event["reason"] = json!(reason);
            }
            events.push(event);
        }
    }
}

impl Drop for Tasks {
    fn drop(&mut self) {
        self.cancel_all();
        for task in &mut self.0 {
            if let Some(worker) = task.worker.take() {
                let _ = worker.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn failed_task_has_only_a_safe_reason() {
        let mut tasks = Tasks::default();
        let deadline = Instant::now() + Duration::from_secs(2);
        tasks.start("disk", deadline, |_| {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "private path",
            ))
        });
        let mut events = vec![];
        while events.is_empty() && Instant::now() < deadline {
            tasks.drain(&mut events);
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(events[0]["reason"], "access_denied");
        assert_eq!(tasks.status()[0]["reason"], "access_denied");
        assert!(!json!(tasks.status()).to_string().contains("private"));
        assert!(!events[0].to_string().contains("private"));
    }
    #[test]
    fn independent_cancellation_and_capacity() {
        let mut tasks = Tasks::default();
        let deadline = Instant::now() + Duration::from_secs(2);
        for id in 1..=2 {
            assert_eq!(
                tasks.start("test", deadline, |stop| {
                    while !stop() {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Ok(json!("withheld"))
                })["id"],
                id
            );
        }
        assert_eq!(
            tasks.start("test", deadline, |_| unreachable!())["reason"],
            "busy"
        );
        assert!(!tasks.cancel(0) && !tasks.cancel(3));
        assert!(tasks.cancel(1));
        let mut events = vec![];
        while events.is_empty() && Instant::now() < deadline {
            tasks.drain(&mut events);
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(events[0]["event"], "cancelled");
        assert!(events[0]["result"].is_null());
        assert_eq!(tasks.status()[1]["state"], "running");
        assert_eq!(tasks.start("test", deadline, |_| Ok(Value::Null))["id"], 3);
    }
}
