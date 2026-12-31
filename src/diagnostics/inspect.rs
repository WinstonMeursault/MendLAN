//! Bounded read-only snapshots. No remote command, provider or path arguments.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io,
    time::{Duration, Instant},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Topic {
    System,
    Hardware,
    Drivers,
    Disk,
    Battery,
    Performance,
    Crash,
    Network,
}

impl Topic {
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Hardware => "hardware",
            Self::Drivers => "drivers",
            Self::Disk => "disk",
            Self::Battery => "battery",
            Self::Performance => "performance",
            Self::Crash => "crash",
            Self::Network => "network",
        }
    }
}

pub fn reason(e: &io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::NotFound => "component_missing",
        io::ErrorKind::PermissionDenied => "access_denied",
        io::ErrorKind::TimedOut => "timeout",
        io::ErrorKind::Unsupported => "unsupported",
        io::ErrorKind::InvalidData => "invalid_data",
        io::ErrorKind::FileTooLarge => "result_too_large",
        io::ErrorKind::Interrupted => "cancelled",
        _ => "collection_failed",
    }
}

pub fn inspect(topic: Topic, cancel: &dyn Fn() -> bool) -> io::Result<Value> {
    let deadline = Instant::now() + Duration::from_secs(25);
    if cancel() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let mut data = if matches!(topic, Topic::Network) {
        let interfaces = if_addrs::get_if_addrs()?;
        let private = interfaces
            .iter()
            .filter(|i| matches!(i.ip(),std::net::IpAddr::V4(ip) if ip.is_private()))
            .count();
        let local = interfaces
            .iter()
            .filter(|i| matches!(i.ip(),std::net::IpAddr::V4(ip) if ip.is_link_local()))
            .count();
        json!({"private_ipv4_count":private,"link_local_ipv4_count":local})
    } else {
        #[cfg(unix)]
        {
            super::unix::inspect(topic, deadline, cancel)?
        }
        #[cfg(windows)]
        {
            windows(topic, deadline, cancel)?
        }
    };
    if cancel() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    if Instant::now() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    if data.is_null() {
        data = json!({"issue":"no_data"});
    }
    data["topic"] = json!(topic);
    data["platform"] = json!(std::env::consts::OS);
    data["collected_utc"] = json!(OffsetDateTime::now_utc().format(&Rfc3339).unwrap());
    if serde_json::to_vec(&data)?.len() > 20 * 1024 {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(data)
}

#[cfg(windows)]
fn windows(topic: Topic, deadline: Instant, cancel: &dyn Fn() -> bool) -> io::Result<Value> {
    use super::hardware::{product, version};
    let mut cmd = crate::privilege::powershell()?;
    cmd.arg(include_str!("inspect.ps1"))
        .env("MENDLAN_TOPIC", json!(topic).as_str().unwrap());
    let mut data: Value = serde_json::from_slice(&super::capture(&mut cmd, deadline, cancel)?)?;
    if !data.is_object() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if data["issue"] == "access_denied" {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if data["issue"] == "collection_failed" {
        return Err(io::Error::other("collector failed"));
    }
    // Product fields can contain user-assigned labels. Never forward unknown text.
    fn filter(v: &mut Value, key: &str) {
        match v {
            Value::Array(items) => {
                for item in items {
                    filter(item, key)
                }
            }
            Value::Object(map) => {
                for (k, item) in map {
                    filter(item, k)
                }
            }
            Value::String(s) => {
                let value = match key {
                    "issue" | "issues" | "class" | "health" => Some(s.as_str()),
                    "version" | "build" | "firmware" | "baseboard" => version(s),
                    "time_utc" | "boot_utc" => {
                        OffsetDateTime::parse(s, &Rfc3339).ok().map(|_| s.as_str())
                    }
                    _ => product(s.split(" @ ").next().unwrap_or_default()),
                };
                *v = json!(value);
            }
            _ => (),
        }
    }
    filter(&mut data, "");
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_topics_and_cancellation() {
        assert!(serde_json::from_str::<Topic>(r#""shell""#).is_err());
        assert_eq!(
            reason(&inspect(Topic::Disk, &|| true).unwrap_err()),
            "cancelled"
        );
        let error = io::Error::new(io::ErrorKind::PermissionDenied, "private");
        assert_eq!(reason(&error), "access_denied");
    }
}
