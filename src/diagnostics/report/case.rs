//! Read one bounded session. Only known fields and fixed vocabulary reach the report.
use super::{Format, invalid, timestamp, utc};
use crate::diagnostics::inspect::Topic;
use clap::ValueEnum;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, io};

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
        "timeout"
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
        | "health_unavailable"
        | "health_timeout"
        | "disk_links_partial"
        | "disk_links_unavailable"
        | "disk_topology_changed"
        | "battery_links_partial"
        | "events_partial"
        | "events_limit"
        | "events_unavailable"
        | "events_access_denied"
        | "drivers_limit"
        | "scan_limit"
        | "page_limit"
        | "cursor_stale"
        | "no_visible_kernel_events"
        | "warning_level_unavailable"
        | "gateway_unavailable"
        | "dns_unavailable"
        | "directory_unavailable" => s,
        _ => "other_limit",
    }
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
            "events" | "findings" | "bugchecks" | "volumes" | "physical_disks" | "disks"
            | "batteries" | "problems" | "partitions" => {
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
            "source" | "channel" | "health" | "smart_status" | "class" | "level"
                if v.is_string() =>
            {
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
            "truncated"
            | "timeline_truncated"
            | "has_more"
            | "system"
            | "memory_dump_present"
            | "gateway_configured"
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
            | "private_ipv4_count"
            | "link_local_ipv4_count"
            | "interface_count"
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
    Ok(out)
}

pub(super) fn emit(bytes: &[u8], format: Format) -> io::Result<()> {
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
            session = row.session.clone()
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
            Some(
                s @ ("basic" | "crash" | "gpu" | "slow" | "battery" | "disk" | "network" | "app"),
            ) => s,
            None => "manual",
            _ => return Err(invalid()),
        };
        let kind = row.kind.as_str();
        if !matches!(kind, "logs" | "diagnose" | "monitor") && Topic::from_str(kind, false).is_err()
        {
            return Err(invalid());
        }
        let state = row.event.as_deref().unwrap_or("completed");
        let r = &row.result;
        let data = match state {
            "failed" | "cancelled" if r.is_null() => {
                json!({"issue":reason(row.reason.as_deref().ok_or_else(invalid)?)})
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
        records.push(
            json!({"id":row.id,"kind":kind,"event":state,"recorded_utc":recorded,"focus":focus,"data":data,"guidance":guidance}),
        );
    }
    if records.is_empty() || (bundle && records.len() != super::offline::KINDS.len()) {
        return Err(invalid());
    }
    markers.sort_by_key(|m| m.at);
    for record in &mut records {
        if record["kind"] == "monitor" && record["event"] == "completed" {
            record["performance_timeline"] = super::timeline::build(&record["data"], &markers)?;
        }
    }
    let legacy = session.is_none();
    match format {
        Format::Summary => println!(
            "{}",
            json!({"platform":platform,"legacy_unverified":legacy,"records":records})
        ),
        Format::Markdown => {
            println!(
                "# MendLAN 维修报告\n\n平台 {}，共 {} 项。记录时间不代表故障时间。未记录的任务及故障原因无法推断。",
                platform.unwrap_or("未知"),
                records.len()
            );
            if legacy {
                println!("\n旧版记录缺少会话标识和保存时间，无法核实是否来自同一设备。")
            }
            for row in records {
                println!(
                    "\n## 任务 {}  {} / {}  {}\n",
                    row["id"],
                    row["focus"].as_str().unwrap(),
                    row["kind"].as_str().unwrap(),
                    row["event"].as_str().unwrap()
                );
                if let Some(t) = row["recorded_utc"].as_str() {
                    println!("记录时间 {t}\n")
                }
                for note in row["guidance"].as_array().unwrap() {
                    println!(
                        "- 观测　{}\n- 可能原因　{}\n- 建议　{}\n",
                        note["observation"].as_str().unwrap(),
                        note["hypothesis"].as_str().unwrap(),
                        note["suggestion"].as_str().unwrap()
                    );
                }
                if let Some(timeline) = row.get("performance_timeline") {
                    super::timeline::markdown(&row["data"], timeline);
                    continue;
                }
                for (key, value) in row["data"].as_object().unwrap() {
                    println!("- `{key}`  `{value}`")
                }
            }
        }
    }
    Ok(())
}
