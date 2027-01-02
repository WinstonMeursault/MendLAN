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

// Never combine the legacy parallel arrays or mix energy and charge units.
pub(super) fn battery_health(row: &mut Value) {
    for unit in ["mwh", "uwh", "mah", "uah"] {
        if let (Some(design), Some(full)) = (
            row[format!("design_{unit}")].as_u64(),
            row[format!("full_{unit}")].as_u64(),
        ) && design > 0
            && full > 0
            && design < u32::MAX as u64
            && full < u32::MAX as u64
        {
            row["health_percent"] = json!((10000.0 * full as f64 / design as f64).round() / 100.0);
            break;
        }
    }
}

// Microsoft Bug Check Code Reference. Names identify stop conditions, not causes.
pub(super) fn label_bugchecks(data: &mut Value) {
    let Some(rows) = data.get_mut("bugchecks").and_then(Value::as_array_mut) else {
        return;
    };
    let code = |row: &Value| {
        u32::try_from(row["code"].as_u64()?)
            .ok()
            .filter(|n| *n != 0)
    };
    let mut counts = std::collections::BTreeMap::new();
    for n in rows.iter().filter_map(code) {
        *counts.entry(n).or_insert(0usize) += 1;
    }
    for row in rows {
        let Some(n) = code(row) else { continue };
        row["observed_count"] = json!(counts[&n]);
        let name = match n {
            0x0A => "IRQL_NOT_LESS_OR_EQUAL",
            0x1A => "MEMORY_MANAGEMENT",
            0x3B => "SYSTEM_SERVICE_EXCEPTION",
            0x50 => "PAGE_FAULT_IN_NONPAGED_AREA",
            0x7B => "INACCESSIBLE_BOOT_DEVICE",
            0x7E => "SYSTEM_THREAD_EXCEPTION_NOT_HANDLED",
            0x9F => "DRIVER_POWER_STATE_FAILURE",
            0xD1 => "DRIVER_IRQL_NOT_LESS_OR_EQUAL",
            0xEF => "CRITICAL_PROCESS_DIED",
            0x101 => "CLOCK_WATCHDOG_TIMEOUT",
            0x116 => "VIDEO_TDR_FAILURE",
            0x124 => "WHEA_UNCORRECTABLE_ERROR",
            0x133 => "DPC_WATCHDOG_VIOLATION",
            _ => continue,
        };
        row["stop_name"] = json!(name);
    }
}

fn address_counts(addresses: impl Iterator<Item = std::net::IpAddr>) -> Value {
    use std::net::IpAddr;
    let (mut v4, mut private, mut link4, mut v6, mut link6) = (0, 0, 0, 0, 0);
    for ip in addresses {
        if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
            continue;
        }
        match ip {
            IpAddr::V4(addr) if !addr.is_broadcast() => {
                v4 += 1;
                private += i32::from(addr.is_private());
                link4 += i32::from(addr.is_link_local());
            }
            IpAddr::V6(addr) => {
                v6 += 1;
                link6 += i32::from(addr.is_unicast_link_local());
            }
            _ => {}
        }
    }
    json!({"ipv4_count":v4, "private_ipv4_count":private, "link_local_ipv4_count":link4,
        "ipv6_count":v6, "link_local_ipv6_count":link6})
}

pub fn inspect(topic: Topic, cancel: &dyn Fn() -> bool) -> io::Result<Value> {
    let deadline = Instant::now() + Duration::from_secs(25);
    if cancel() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let mut data = if matches!(topic, Topic::Network) {
        let interfaces = if_addrs::get_if_addrs()?;
        let mut network = address_counts(interfaces.iter().map(|i| i.ip()));
        let count = interfaces
            .iter()
            .map(|i| &i.name)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        network["interface_count"] = json!(count);
        #[cfg(windows)]
        match windows(topic, false, deadline, cancel) {
            Ok(config) => {
                for key in [
                    "gateway_configured",
                    "dns_configured",
                    "ipv4_gateway_configured",
                    "ipv6_gateway_configured",
                    "ipv4_dns_configured",
                    "ipv6_dns_configured",
                ] {
                    if let Some(flag) = config[key].as_bool() {
                        network[key] = json!(flag);
                    }
                }
            }
            Err(_) => {
                network["issues"] = json!([
                    "gateway_unavailable",
                    "ipv6_gateway_unavailable",
                    "dns_unavailable"
                ])
            }
        }
        #[cfg(unix)]
        super::unix::network(&mut network, deadline, cancel);
        network
    } else {
        #[cfg(unix)]
        {
            super::unix::inspect(topic, deadline, cancel)?
        }
        #[cfg(windows)]
        {
            windows(topic, false, deadline, cancel)?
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
    if matches!(topic, Topic::Performance) {
        #[cfg(target_os = "linux")]
        super::unix::sensors(&mut data);
        let until = deadline.min(Instant::now() + Duration::from_secs(2));
        super::monitor::gpu_snapshot(&mut data, until, cancel);
        if cancel() {
            return Err(io::ErrorKind::Interrupted.into());
        }
    }
    if matches!(topic, Topic::Battery) {
        battery_health(&mut data);
        if let Some(packs) = data.get_mut("batteries").and_then(Value::as_array_mut) {
            for pack in packs {
                battery_health(pack);
            }
        }
    }
    if matches!(topic, Topic::Crash) {
        label_bugchecks(&mut data);
    }
    data["topic"] = json!(topic);
    data["platform"] = json!(std::env::consts::OS);
    data["collected_utc"] = json!(OffsetDateTime::now_utc().format(&Rfc3339).unwrap());
    if serde_json::to_vec(&data)?.len() > 20 * 1024 {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(data)
}

#[cfg(any(windows, test))]
fn attach_health(data: &mut Value, health: io::Result<Value>) {
    match health {
        Ok(extra) if extra["issue"].is_null() && extra["issues"].is_array() => {
            for key in [
                "disks",
                "volumes",
                "partitions",
                "physical_disks",
                "smart_predict_failure",
                "issues",
            ] {
                if let Some(v) = extra.get(key) {
                    data[key] = v.clone();
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::TimedOut => {
            data["issues"] = json!(["health_timeout", "smart_unavailable"])
        }
        _ => data["issues"] = json!(["health_unavailable", "smart_unavailable"]),
    }
}

#[cfg(windows)]
pub(super) fn windows(
    topic: Topic,
    sampling: bool,
    deadline: Instant,
    cancel: &dyn Fn() -> bool,
) -> io::Result<Value> {
    use super::hardware::{product, version};
    let query = |name: &str, until| -> io::Result<Value> {
        let mut cmd = crate::privilege::powershell()?;
        cmd.arg(include_str!("inspect.ps1"))
            .env("MENDLAN_TOPIC", name)
            .env("MENDLAN_MONITOR", if sampling { "1" } else { "0" });
        Ok(serde_json::from_slice(&super::capture(
            &mut cmd, until, cancel,
        )?)?)
    };
    let mut data = query(topic.name(), deadline)?;
    if !data.is_object() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if data["issue"] == "access_denied" {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if data["issue"] == "collection_failed" {
        return Err(io::Error::other("collector failed"));
    }
    if matches!(topic, Topic::Disk) {
        // The storage provider can stall even when logical volumes are readable.
        let until = deadline.min(Instant::now() + Duration::from_secs(9));
        attach_health(&mut data, query("health", until));
    }
    if matches!(topic, Topic::System) {
        use windows_sys::Win32::System::SystemInformation::{
            FirmwareTypeBios, FirmwareTypeUefi, GetFirmwareType,
        };
        let mut mode = 0;
        // SAFETY: the call writes one FIRMWARE_TYPE to this stack variable.
        if unsafe { GetFirmwareType(&mut mode) } != 0
            && (mode == FirmwareTypeUefi || mode == FirmwareTypeBios)
        {
            data["uefi"] = json!(mode == FirmwareTypeUefi);
        }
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
                    "firmware_date" => super::hardware::date(s),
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
    if let Some(gpus) = data["gpu"].as_array() {
        let versions: Vec<_> = gpus
            .iter()
            .filter_map(|gpu| super::hardware::driver_version(gpu["version"].as_str()?))
            .collect();
        data["gpu_driver_versions"] = json!(versions);
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_totals_exclude_loopback_and_non_host_addresses() {
        let ips = [
            "127.0.0.1",
            "::1",
            "::",
            "0.0.0.0",
            "224.0.0.1",
            "ff02::1",
            "255.255.255.255",
            "169.254.1.1",
            "192.168.0.5",
            "192.0.2.1",
            "fe80::1",
            "fd00::1",
            "2001:db8::1",
        ];
        assert_eq!(
            address_counts(ips.iter().map(|ip| ip.parse().unwrap())),
            json!({
                "ipv4_count":3,"private_ipv4_count":1,"link_local_ipv4_count":1,
                "ipv6_count":3,"link_local_ipv6_count":1
            })
        );
    }
    #[test]
    fn optional_provider_timeout_preserves_volumes() {
        let mut data = json!({"volumes":[{"bytes":123}]});
        attach_health(&mut data, Err(io::ErrorKind::TimedOut.into()));
        assert_eq!(data["volumes"][0]["bytes"], 123);
        assert_eq!(data["issues"][0], "health_timeout");
        assert!(data["disks"].is_null());
        attach_health(
            &mut data,
            Ok(
                json!({"disks":[{"bytes":456,"disk_id":2}],"volumes":[{"partition_ids":[1]}],"partitions":[{"partition_id":1,"disk_id":2}],"physical_disks":[{"disk_id":2}],"issues":[],"private":"secret"}),
            ),
        );
        assert_eq!(data["disks"][0]["bytes"], 456);
        assert_eq!(
            data["volumes"][0]["partition_ids"][0],
            data["partitions"][0]["partition_id"]
        );
        assert_eq!(
            data["partitions"][0]["disk_id"],
            data["physical_disks"][0]["disk_id"]
        );
        assert!(data["private"].is_null());
    }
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
