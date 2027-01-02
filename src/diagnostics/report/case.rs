//! Read one bounded session. Only known fields and fixed vocabulary reach the report.
pub(super) use super::timestamp;
use super::{Format, invalid, utc};
use crate::diagnostics::inspect::Topic;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, io};

#[derive(Serialize)]
pub(super) struct CaseRecord {
    pub(super) id: u8,
    pub(super) kind: String,
    pub(super) event: &'static str,
    pub(super) recorded_utc: Value,
    pub(super) focus: &'static str,
    pub(super) data: Value,
    pub(super) guidance: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) performance_timeline: Option<Value>,
}

pub(super) struct ParsedCase {
    pub(super) platform: Option<&'static str>,
    pub(super) session: Option<String>,
    pub(super) legacy_unverified: bool,
    pub(super) bundle: bool,
    pub(super) records: Vec<CaseRecord>,
    pub(super) markers: Vec<super::timeline::Marker>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    bundle_version: Option<u8>,
    id: u8,
    kind: String,
    focus: Option<String>,
    event: Option<String>,
    reason: Option<String>,
    session: Option<String>,
    recorded_utc: Option<String>,
    result: Value,
}

pub(crate) fn reason(s: &str) -> &str {
    match s {
        "显卡信息不可用" => "gpu_unavailable",
        "驱动信息不可用" => "drivers_unavailable",
        "驱动仅取前 512 项" => "drivers_limit",
        "时间线仅展示最近 64 条已识别事件" => "timeline_limit",
        "部分事件正文不可用" => "message_unavailable",
        "系统信息不可用" => "system_unavailable",
        "gpu_unavailable"
        | "drivers_unavailable"
        | "timeline_limit"
        | "message_unavailable"
        | "system_unavailable"
        | "collection_timed_out"
        | "timeout"
        | "access_denied"
        | "component_missing"
        | "unsupported"
        | "invalid_data"
        | "result_too_large"
        | "worker_failed"
        | "collection_failed"
        | "cancelled"
        | "no_data"
        | "smart_unavailable"
        | "smart_unsupported"
        | "frequency_unavailable"
        | "counters_unavailable"
        | "modules_unavailable"
        | "modules_limit"
        | "slots_unavailable"
        | "firmware_unavailable"
        | "reliability_partial"
        | "health_unavailable"
        | "health_timeout"
        | "disk_links_partial"
        | "disk_links_unavailable"
        | "disk_topology_changed"
        | "battery_status_unavailable"
        | "battery_links_partial"
        | "events_partial"
        | "events_limit"
        | "crash_files_limit"
        | "dump_metadata_unavailable"
        | "bugchecks_limit"
        | "events_unavailable"
        | "events_access_denied"
        | "drivers_limit"
        | "scan_limit"
        | "page_limit"
        | "cursor_stale"
        | "no_visible_kernel_events"
        | "warning_level_unavailable"
        | "gateway_unavailable"
        | "ipv6_gateway_unavailable"
        | "dns_unavailable"
        | "directory_unavailable" => s,
        _ => "other_limit",
    }
}

// Restrict each field to recognizable release formats. A generic token can be a hostname.
fn release_version<'a>(field: &str, raw: &'a str) -> Option<&'a str> {
    let v = super::super::hardware::version(raw)?;
    let digits = |s: &str| (1..=5).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let numeric = |s: &str| s.split('.').count() <= 3 && s.split('.').all(digits);
    let valid = match field {
        "firmware" => {
            numeric(v)
                || v.split_once('.').is_some_and(|(prefix, n)| {
                    prefix.len() == 1 && prefix.as_bytes()[0].is_ascii_uppercase() && digits(n)
                })
        }
        "build" => {
            numeric(v)
                || matches!(v.as_bytes(), [b'0'..=b'9', b'0'..=b'9', b'A'..=b'Z', ..] if digits(&v[3..]))
        }
        "version" | "os_version" => {
            let base = match v.split_once('-') {
                Some((n, "arm64" | "x86" | "amd64" | "x64")) => n,
                Some(_) => return None,
                None => v,
            };
            numeric(base)
                || matches!(
                    base.as_bytes(),
                    [b'0'..=b'9', b'0'..=b'9', b'H', b'1' | b'2']
                )
        }
        _ => false,
    };
    valid.then_some(v)
}

// Do not copy arbitrary keys, provider strings, cursor contents or narrative text.
pub(super) fn facts(data: &Value, depth: usize) -> io::Result<Value> {
    if depth > 3 {
        return Err(invalid());
    }
    let mut out = json!({});
    for (k, v) in data.as_object().ok_or_else(invalid)? {
        if v.is_null() {
            continue;
        }
        let value = match k.as_str() {
            "collected_utc"
            | "time_utc"
            | "boot_utc"
            | "start_utc"
            | "end_utc"
            | "from"
            | "to"
            | "time"
            | "latest_utc"
            | "latest_modified_utc" => json!(utc(timestamp(v.as_str().ok_or_else(invalid)?)?)?),
            "cpu" | "gpu" if v.is_array() => Value::Array(
                v.as_array()
                    .unwrap()
                    .iter()
                    .take(16)
                    .filter_map(|item| {
                        let name = item.as_str().or_else(|| item["model"].as_str())?;
                        super::super::hardware::product(name).map(|model| json!(model))
                    })
                    .collect(),
            ),
            "coverage" | "query" | "hardware" => facts(v, depth + 1)?,
            "memory_modules" | "events" | "findings" | "bugchecks" | "crash_files" | "volumes"
            | "physical_disks" | "disks" | "batteries" | "problems" | "partitions" => {
                let rows = v.as_array().ok_or_else(invalid)?;
                if rows.len() > 64 {
                    return Err(invalid());
                }
                Value::Array(
                    rows.iter()
                        .map(|v| facts(v, depth + 1))
                        .collect::<io::Result<_>>()?,
                )
            }
            "issues" => Value::Array(
                v.as_array()
                    .ok_or_else(invalid)?
                    .iter()
                    .take(32)
                    .map(|s| json!(reason(s.as_str().unwrap_or_default())))
                    .collect(),
            ),
            "issue" => json!(reason(v.as_str().ok_or_else(invalid)?)),
            "source" | "channel" | "health" | "smart_status" | "level" if v.is_string() => {
                match v.as_str().unwrap() {
                    "system"
                    | "application"
                    | "kernel"
                    | "critical"
                    | "error"
                    | "warning"
                    | "info"
                    | "all"
                    | "Healthy"
                    | "Warning"
                    | "Unhealthy"
                    | "Verified"
                    | "Failing"
                    | "DISPLAY"
                    | "NET"
                    | "DISKDRIVE"
                    | "Kernel-Power"
                    | "Microsoft-Windows-Kernel-Power"
                    | "Microsoft-Windows-WHEA-Logger"
                    | "WHEA-Logger"
                    | "Microsoft-Windows-WER-SystemErrorReporting"
                    | "WER"
                    | "EventLog"
                    | "Display"
                    | "nvlddmkm"
                    | "Disk"
                    | "disk"
                    | "macOS kernel"
                    | "Linux kernel"
                    | "Application Error"
                    | "Windows Error Reporting"
                    | "Application Hang" => v.clone(),
                    _ => json!("other"),
                }
            }
            "class" if v.is_string() => match v.as_str().unwrap() {
                "DISPLAY" | "NET" | "MEDIA" | "HDC" | "SCSIADAPTER" | "DISKDRIVE" | "BLUETOOTH"
                | "USB" | "OTHER" => v.clone(),
                _ => json!("other"),
            },
            "file_type" if v.is_string() => match v.as_str().unwrap() {
                "panic" | "crash" | "minidump" | "memory_dump" => v.clone(),
                _ => json!("other"),
            },
            "build" | "firmware" | "os_version" | "version" if v.is_string() => {
                let Some(ver) = release_version(k, v.as_str().unwrap()) else {
                    continue;
                };
                json!(ver)
            }
            "gpu_driver_versions" if v.is_array() => Value::Array(
                v.as_array()
                    .unwrap()
                    .iter()
                    .take(8)
                    .filter_map(|v| {
                        super::super::hardware::driver_version(v.as_str()?).map(|n| json!(n))
                    })
                    .collect(),
            ),
            "firmware_date" if v.as_str().and_then(super::super::hardware::date).is_some() => {
                v.clone()
            }
            "memory_slots"
            | "memory_modules_installed"
            | "physical_cores"
            | "logical_processors"
            | "speed"
                if v.as_u64().is_some_and(|n| (1..=65535).contains(&n)) =>
            {
                v.clone()
            }
            "smbios_type" | "form_factor" if v.as_u64().is_some_and(|n| (1..=255).contains(&n)) => {
                v.clone()
            }
            "voltage_mv" if v.as_u64().is_some_and(|n| (1..=100000).contains(&n)) => v.clone(),
            "battery_power_mw"
                if v.as_i64()
                    .is_some_and(|n| (-1000000..=1000000).contains(&n)) =>
            {
                v.clone()
            }
            "external_power"
            | "uefi"
            | "nvme"
            | "truncated"
            | "bugchecks_truncated"
            | "timeline_truncated"
            | "has_more"
            | "system"
            | "memory_dump_present"
            | "gateway_configured"
            | "ipv4_gateway_configured"
            | "ipv6_gateway_configured"
            | "ipv4_dns_configured"
            | "ipv6_dns_configured"
            | "dns_configured"
                if v.is_boolean() =>
            {
                v.clone()
            }
            "id"
            | "partition_ids"
            | "cycles"
            | "design_mwh"
            | "full_mwh"
            | "charge_percent"
            | "smart_predict_failure"
                if v.is_array() =>
            {
                let a = v.as_array().unwrap();
                if a.len() > 32
                    || !a
                        .iter()
                        .all(|x| x.is_u64() || x.is_boolean() || x.is_null())
                {
                    return Err(invalid());
                }
                v.clone()
            }
            "smart_predict_failure" if v.is_boolean() => v.clone(),
            "wear_percent" | "critical_warning" if v.as_u64().is_some_and(|n| n <= 255) => {
                v.clone()
            }
            "cpu_frequency_mhz" if v.as_u64().is_some_and(|n| (1..=20000).contains(&n)) => {
                v.clone()
            }
            "gpu_provider"
                if matches!(v.as_str(), Some("ioreg" | "amdgpu" | "nvidia-smi" | "none")) =>
            {
                v.clone()
            }
            "gpu_percent" if v.as_f64().is_some_and(|n| (0.0..=100.0).contains(&n)) => v.clone(),
            "vram_used_bytes" if v.is_u64() => v.clone(),
            "gpu_power_w" if v.as_f64().is_some_and(|n| n >= 0.0) => v.clone(),
            "fan_rpm" if v.is_array() => Value::Array(
                v.as_array()
                    .unwrap()
                    .iter()
                    .take(16)
                    .filter_map(|v| v.as_u64().filter(|n| *n <= 100000).map(Value::from))
                    .collect(),
            ),
            "cpu_temp_c" | "gpu_temp_c" | "temperature_c"
                if v.as_f64().is_some_and(|n| (-50.0..=150.0).contains(&n)) =>
            {
                v.clone()
            }
            "unsafe_shutdowns"
            | "power_on_hours"
            | "media_errors"
            | "read_errors_uncorrected"
            | "write_errors_uncorrected"
                if v.is_u64() =>
            {
                v.clone()
            }
            "ipv4_count"
            | "ipv6_count"
            | "link_local_ipv6_count"
            | "private_ipv4_count"
            | "link_local_ipv4_count"
            | "interface_count"
                if v.is_u64() =>
            {
                v.clone()
            }
            "count"
            | "id"
            | "level"
            | "page"
            | "limit"
            | "event_count"
            | "driver_count"
            | "problem_count"
            | "loaded_count"
            | "hours"
            | "memory_bytes"
            | "available_memory_bytes"
            | "used_memory_bytes_approx"
            | "total_memory_bytes"
            | "cpu_percent"
            | "disk_bytes_per_second"
            | "first_disk_mb_per_second"
            | "battery_id"
            | "partition_id"
            | "disk_id"
            | "volume_id"
            | "bytes"
            | "system_volume_bytes"
            | "free_bytes"
            | "cycles"
            | "design_mwh"
            | "full_mwh"
            | "charge_percent"
            | "design_mah"
            | "full_mah"
            | "design_uwh"
            | "full_uwh"
            | "design_uah"
            | "full_uah"
            | "minidump_count"
            | "code"
                if v.is_number() =>
            {
                v.clone()
            }
            _ => continue,
        };
        out[k] = value;
    }
    if out.get("battery_id").is_some() || data["topic"] == "battery" {
        crate::diagnostics::inspect::battery_health(&mut out);
    }
    if data["topic"] == "crash" {
        crate::diagnostics::inspect::label_bugchecks(&mut out);
    }
    Ok(out)
}

/// 单文件大小上限：8 MiB，与 `report::convert` 保持一致。
pub(super) const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;

/// 严格校验并读取本地普通文件（禁止 `-`、目录、符号链接与超过 8 MiB 的文件）。
/// 所有错误均返回固定安全描述文本，绝不回显路径或文件内容。
pub(super) fn read_case_file(path: &std::path::Path) -> io::Result<ParsedCase> {
    if path == std::path::Path::new("-") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "stdin '-' is not supported for this report",
        ));
    }
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| io::Error::new(e.kind(), "failed to read input file"))?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file",
        ));
    }
    let file = std::fs::File::open(path)
        .map_err(|e| io::Error::new(e.kind(), "failed to open input file"))?;
    let open_meta = file
        .metadata()
        .map_err(|e| io::Error::new(e.kind(), "failed to read input file"))?;
    if !open_meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file",
        ));
    }
    if open_meta.len() > MAX_FILE_BYTES as u64 {
        return Err(invalid());
    }
    use std::io::Read;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| io::Error::new(e.kind(), "failed to read input file"))?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(invalid());
    }
    parse(&bytes)
}

pub(super) fn parse(bytes: &[u8]) -> io::Result<ParsedCase> {
    if !bytes.ends_with(b"\n") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete JSONL record or invalid report",
        ));
    }
    let mut ids = BTreeSet::new();
    let mut records = vec![];
    let mut markers = vec![];
    let mut session = None;
    let mut platform = None;
    let mut bundle = false;
    for line in std::str::from_utf8(bytes).map_err(|_| invalid())?.lines() {
        if line.len() > 65535 {
            return Err(invalid());
        }
        let row: Row = serde_json::from_str(line).map_err(|_| invalid())?;
        if records.is_empty() {
            bundle = row.bundle_version.is_some();
        }
        if bundle != row.bundle_version.is_some() {
            return Err(invalid());
        }
        if let Some(version) = row.bundle_version {
            if version != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "unsupported offline bundle version",
                ));
            }
            if row.id as usize != records.len() + 1
                || super::offline::KINDS.get(records.len()).copied() != Some(row.kind.as_str())
                || row.session.is_none()
                || row.focus.as_deref() != Some("basic")
                || row.event.is_none()
            {
                return Err(invalid());
            }
        }
        if !(1..=32).contains(&row.id) || !ids.insert(row.id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate or invalid task ID",
            ));
        }
        if records.is_empty() {
            session = row.session.clone();
        }
        if row.session != session {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "mixed sessions"));
        }
        let recorded = match (&session, row.recorded_utc) {
            (None, None) if row.event.is_none() => Value::Null,
            (Some(id), Some(t)) if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) => {
                json!(utc(timestamp(&t)?)?)
            }
            _ => return Err(invalid()),
        };
        let focus = match row.focus.as_deref() {
            Some("basic") => "basic",
            Some("crash") => "crash",
            Some("gpu") => "gpu",
            Some("slow") => "slow",
            Some("battery") => "battery",
            Some("disk") => "disk",
            Some("network") => "network",
            Some("app") => "app",
            None => "manual",
            _ => return Err(invalid()),
        };
        let kind = row.kind.as_str();
        if !matches!(kind, "logs" | "diagnose" | "monitor") && Topic::from_str(kind, false).is_err()
        {
            return Err(invalid());
        }
        let state = match row.event.as_deref() {
            None | Some("completed") => "completed",
            Some("failed") => "failed",
            Some("cancelled") => "cancelled",
            _ => return Err(invalid()),
        };
        let r = &row.result;
        let data = match state {
            "failed" | "cancelled" if r.is_null() => {
                json!({"issue": reason(row.reason.as_deref().ok_or_else(invalid)?)})
            }
            "completed" if !crate::attended::export::sensitive(r) => {
                let valid = match kind {
                    "monitor" => true,
                    "logs" => r["query"]["messages"] == false && r["events"].is_array(),
                    "diagnose" => r["findings"].is_array() && r.get("events").is_none(),
                    _ => r["topic"] == kind,
                };
                if !valid {
                    return Err(invalid());
                }
                let os = match r["platform"].as_str() {
                    Some("Windows" | "windows") => Some("windows"),
                    Some("macOS" | "macos") => Some("macos"),
                    Some("Linux" | "linux") => Some("linux"),
                    Some("未知") | None => None,
                    _ => return Err(invalid()),
                };
                if os.is_some() && platform.is_some() && os != platform {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "mixed platforms",
                    ));
                }
                platform = platform.or(os);
                match kind {
                    "monitor" => crate::diagnostics::monitor::checked(r).map_err(|_| invalid())?,
                    "logs" => {
                        super::timeline::markers(&mut markers, row.id, &r["events"], "time")?;
                        facts(r, 0)?
                    }
                    "diagnose" => {
                        super::timeline::markers(&mut markers, row.id, &r["timeline"], "utc")?;
                        facts(r, 0)?
                    }
                    _ => facts(r, 0)?,
                }
            }
            _ => return Err(invalid()),
        };
        let guidance = crate::diagnostics::advice::assess(kind, &data);
        records.push(CaseRecord {
            id: row.id,
            kind: row.kind,
            event: state,
            recorded_utc: recorded,
            focus,
            data,
            guidance,
            performance_timeline: None,
        });
    }
    if records.is_empty() || (bundle && records.len() != super::offline::KINDS.len()) {
        return Err(invalid());
    }
    markers.sort_by_key(|m| m.at);
    for record in &mut records {
        if record.kind == "monitor" && record.event == "completed" {
            record.performance_timeline = Some(super::timeline::build(&record.data, &markers)?);
        }
    }
    let legacy_unverified = session.is_none();
    Ok(ParsedCase {
        platform,
        session,
        legacy_unverified,
        bundle,
        records,
        markers,
    })
}

pub(super) fn summary(parsed: &ParsedCase) -> Value {
    json!({"platform":parsed.platform,"legacy_unverified":parsed.legacy_unverified,"records":parsed.records})
}

pub(super) fn emit(bytes: &[u8], format: Format) -> io::Result<()> {
    let parsed = parse(bytes)?;
    match format {
        Format::Summary => println!("{}", summary(&parsed)),
        Format::Markdown => {
            println!(
                "# MendLAN 维修报告\n\n平台 {}，共 {} 项。记录时间不代表故障时间。未记录的任务及故障原因无法推断。",
                parsed.platform.unwrap_or("未知"),
                parsed.records.len()
            );
            if parsed.legacy_unverified {
                println!("\n旧版记录缺少会话标识和保存时间，无法核实是否来自同一设备。")
            }
            for row in &parsed.records {
                println!(
                    "\n## 任务 {}  {} / {}  {}\n",
                    row.id, row.focus, row.kind, row.event
                );
                if let Some(t) = row.recorded_utc.as_str() {
                    println!("记录时间 {t}\n")
                }
                for note in &row.guidance {
                    println!(
                        "- 观测　{}\n- 可能原因　{}\n- 建议　{}\n",
                        note["observation"].as_str().unwrap(),
                        note["hypothesis"].as_str().unwrap(),
                        note["suggestion"].as_str().unwrap()
                    );
                }
                if let Some(timeline) = &row.performance_timeline {
                    super::timeline::markdown(&row.data, timeline);
                    continue;
                }
                for (key, value) in row.data.as_object().unwrap() {
                    println!("- `{key}`  `{value}`")
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facts_filters_versions_disk_throughput_and_crash_file_type() {
        let filtered = facts(
            &json!({
                "build": " 26100.1 ",
                "firmware": "F.12",
                "os_version": "15.2-arm64",
                "version": "ignore [link](https://example.org)",
                "first_disk_mb_per_second": 42.5,
                "file_type": "panic"
            }),
            0,
        )
        .unwrap();
        assert_eq!(filtered["build"], "26100.1");
        assert_eq!(filtered["firmware"], "F.12");
        assert_eq!(filtered["os_version"], "15.2-arm64");
        assert!(filtered.get("version").is_none());
        assert_eq!(filtered["first_disk_mb_per_second"], 42.5);
        assert_eq!(filtered["file_type"], "panic");

        let other = facts(
            &json!({
                "file_type": "core_dump",
                "first_disk_mb_per_second": "bad",
                "build": "no-digits"
            }),
            0,
        )
        .unwrap();
        assert_eq!(other["file_type"], "other");
        assert!(other.get("first_disk_mb_per_second").is_none());
        assert!(other.get("build").is_none());
        assert_eq!(facts(&json!({"class": "USB"}), 0).unwrap()["class"], "USB");
        assert_eq!(
            facts(&json!({"class": "private"}), 0).unwrap()["class"],
            "other"
        );
    }

    #[test]
    fn parse_preserves_metadata_and_rejects_invalid_inputs() {
        let session = "0123456789abcdef0123456789abcdef";
        let mut lines = String::new();
        for (idx, kind) in super::super::offline::KINDS.iter().enumerate() {
            let result = if *kind == "diagnose" {
                json!({"platform": "Windows", "findings": []})
            } else {
                json!({"topic": kind, "platform": "windows", "build": "26100"})
            };
            lines.push_str(
                &json!({
                    "bundle_version": 1,
                    "id": idx + 1,
                    "kind": kind,
                    "focus": "basic",
                    "event": "completed",
                    "session": session,
                    "recorded_utc": "2026-12-30T10:00:00Z",
                    "result": result
                })
                .to_string(),
            );
            lines.push('\n');
        }
        let parsed = parse(lines.as_bytes()).unwrap();
        assert!(parsed.bundle);
        assert!(!parsed.legacy_unverified);
        assert_eq!(parsed.platform, Some("windows"));
        assert_eq!(parsed.session.as_deref(), Some(session));
        assert_eq!(parsed.records.len(), 9);
        assert_eq!(parsed.records[0].data["build"], "26100");
        assert_eq!(parsed.records[0].event, "completed");

        let err = parse(lines.trim_end().as_bytes()).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
    #[test]
    fn bugcheck_labels_are_derived_from_observed_codes() {
        let data = facts(
            &json!({"topic":"crash","bugchecks_truncated":true,"bugchecks":[
                {"code":278,"stop_name":"private","observed_count":99},{"code":278},
                {"code":4294967295u64},{"code":null},{"code":4294967296u64}
            ]}),
            0,
        )
        .unwrap();
        let rows = &data["bugchecks"];
        assert_eq!(rows[0]["stop_name"], "VIDEO_TDR_FAILURE");
        assert_eq!(rows[1]["observed_count"], 2);
        assert_eq!(rows[2]["observed_count"], 1);
        assert!(rows[2]["stop_name"].is_null());
        assert!(rows[3]["observed_count"].is_null());
        assert!(rows[4]["observed_count"].is_null());
    }
}
