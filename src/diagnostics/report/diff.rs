//! 脱敏体检包与会话记录的维修前后对比模块。仅处理经 `case::parse` 校验的白名单数据。
mod logs;

use super::case::read_case_file;
use super::{
    Format,
    case::{self, CaseRecord, ParsedCase},
    utc,
};
use crate::diagnostics::hardware;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};
use time::OffsetDateTime;

/// 10 个固定对比主题（按输出顺序排列）。
const DIFF_TOPICS: [&str; 10] = [
    "system",
    "hardware",
    "drivers",
    "disk",
    "battery",
    "performance",
    "crash",
    "network",
    "diagnose",
    "monitor",
];

/// 用于提取 `guidance` 与检测多快照的 11 个固定类型。
const GUIDANCE_KINDS: [&str; 11] = [
    "system",
    "hardware",
    "drivers",
    "disk",
    "battery",
    "performance",
    "crash",
    "network",
    "diagnose",
    "monitor",
    "logs",
];

/// 电池容量单位固定匹配优先级。
const BATTERY_UNITS: [&str; 4] = ["mwh", "uwh", "mah", "uah"];

/// 电池根级可能出现的数组字段名。
const BATTERY_ROOT_ARRAY_FIELDS: [&str; 10] = [
    "charge_percent",
    "cycles",
    "design_mwh",
    "full_mwh",
    "design_mah",
    "full_mah",
    "design_uwh",
    "full_uwh",
    "design_uah",
    "full_uah",
];

/// 性能监控固定 7 项指标键名。
const MONITOR_METRIC_KEYS: [&str; 7] = [
    "cpu_percent",
    "memory_used_bytes",
    "disk_mb_per_second",
    "gpu_percent",
    "vram_used_bytes",
    "gpu_temp_c",
    "gpu_power_w",
];

#[derive(Serialize)]
struct UtcRange {
    earliest: Option<String>,
    latest: Option<String>,
}

#[derive(Serialize)]
struct SideMetadata {
    bundle: bool,
    has_session: bool,
    legacy_unverified: bool,
    platform: Option<&'static str>,
    record_count: usize,
    recorded_utc_range: UtcRange,
    kinds: Vec<String>,
}

#[derive(Serialize)]
struct GuidanceDiffItem {
    kind: String,
    observation: String,
    hypothesis: String,
    suggestion: String,
    before_status: &'static str,
    after_status: &'static str,
}

#[derive(Serialize)]
struct GuidanceDiff {
    new: Vec<GuidanceDiffItem>,
    persisting: Vec<GuidanceDiffItem>,
    not_observed_in_after: Vec<GuidanceDiffItem>,
    not_comparable: Vec<GuidanceDiffItem>,
}

#[derive(Serialize)]
struct IssuesDiff {
    before: Vec<String>,
    after: Vec<String>,
    added: Vec<String>,
    removed: Vec<String>,
}

#[derive(Serialize)]
struct BoolChange {
    before: Option<bool>,
    after: Option<bool>,
    changed: Option<bool>,
}

#[derive(Serialize)]
struct StringChange {
    before: Option<String>,
    after: Option<String>,
    changed: Option<bool>,
}

#[derive(Serialize)]
struct U64Delta {
    before: Option<u64>,
    after: Option<u64>,
    delta: Option<i64>,
}

#[derive(Serialize)]
struct UsizeDelta {
    before: usize,
    after: usize,
    delta: i64,
}

#[derive(Serialize)]
struct OptUsizeDelta {
    before: Option<usize>,
    after: Option<usize>,
    delta: Option<i64>,
}

#[derive(Serialize)]
struct F64Delta {
    before: Option<f64>,
    after: Option<f64>,
    delta: Option<f64>,
}

#[derive(Serialize)]
struct SetDiff {
    before: Vec<String>,
    after: Vec<String>,
    added: Vec<String>,
    removed: Vec<String>,
}

#[derive(Serialize)]
struct SystemSummary {
    boot_utc: StringChange,
    reboot_likely: bool,
    version: StringChange,
    build: StringChange,
    firmware: StringChange,
    issues: IssuesDiff,
}

#[derive(Serialize)]
struct HardwareSummary {
    memory_bytes: U64Delta,
    os_version: StringChange,
    cpu: SetDiff,
    gpu: SetDiff,
    issues: IssuesDiff,
}

#[derive(Serialize)]
struct DriverProblemChange {
    class: String,
    code: u64,
    before_count: Option<usize>,
    after_count: Option<usize>,
    delta: Option<i64>,
}

#[derive(Serialize)]
struct DriversSummary {
    problem_count: U64Delta,
    loaded_count: U64Delta,
    problem_changes: Vec<DriverProblemChange>,
    issues: IssuesDiff,
}

#[derive(Serialize, Default)]
struct HealthCounts {
    healthy: usize,
    warning: usize,
    unhealthy: usize,
    unknown: usize,
}

#[derive(Serialize)]
struct HealthCountsPair {
    before: Option<HealthCounts>,
    after: Option<HealthCounts>,
}

#[derive(Serialize)]
struct DiskSummary {
    volume_count: OptUsizeDelta,
    low_space_volume_count: OptUsizeDelta,
    health_counts: HealthCountsPair,
    smart_anomaly_count: OptUsizeDelta,
    system_volume_paired: bool,
    system_volume_bytes_before: Option<u64>,
    system_volume_bytes_after: Option<u64>,
    system_volume_free_bytes_before: Option<u64>,
    system_volume_free_bytes_after: Option<u64>,
    system_volume_free_bytes_delta: Option<i64>,
    issues: IssuesDiff,
}

#[derive(Serialize)]
struct BatterySummary {
    paired: bool,
    unit: Option<&'static str>,
    before_count: usize,
    after_count: usize,
    design_before: Option<u64>,
    design_after: Option<u64>,
    full_before: Option<u64>,
    full_after: Option<u64>,
    full_delta: Option<i64>,
    health_percent_before: Option<f64>,
    health_percent_after: Option<f64>,
    health_percent_delta: Option<f64>,
    cycles_before: Option<u64>,
    cycles_after: Option<u64>,
    cycles_delta: Option<i64>,
    issues: IssuesDiff,
}

#[derive(Serialize)]
struct PerformanceSummary {
    single_snapshot_only: bool,
    cpu_percent: F64Delta,
    total_memory_bytes: U64Delta,
    available_memory_bytes: U64Delta,
    used_memory_bytes_approx: U64Delta,
    disk_bytes_per_second: F64Delta,
    first_disk_mb_per_second: F64Delta,
    issues: IssuesDiff,
}

#[derive(Serialize)]
struct BoolPair {
    before: Option<bool>,
    after: Option<bool>,
}

#[derive(Serialize)]
struct CrashSummary {
    bugcheck_count: OptUsizeDelta,
    minidump_count: U64Delta,
    memory_dump_present: BoolPair,
    unix_crash_count: U64Delta,
    latest_modified_utc: StringChange,
    issues: IssuesDiff,
}

#[derive(Serialize)]
struct NetworkSummary {
    gateway_configured: BoolChange,
    dns_configured: BoolChange,
    ipv4_gateway_configured: BoolChange,
    ipv6_gateway_configured: BoolChange,
    ipv4_dns_configured: BoolChange,
    ipv6_dns_configured: BoolChange,
    ipv4_count: U64Delta,
    ipv6_count: U64Delta,
    link_local_ipv6_count: U64Delta,
    interface_count: U64Delta,
    private_ipv4_count: U64Delta,
    link_local_ipv4_count: U64Delta,
    issues: IssuesDiff,
}

#[derive(Serialize)]
struct TruncatedPair {
    before: bool,
    after: bool,
}

#[derive(Serialize)]
struct DiagnoseFindingChange {
    source: String,
    id: u64,
    before_count: Option<u64>,
    after_count: Option<u64>,
    delta: Option<i64>,
    before_latest_utc: Option<String>,
    after_latest_utc: Option<String>,
}

#[derive(Serialize)]
struct DiagnoseSummary {
    event_count: U64Delta,
    driver_count: U64Delta,
    truncated: TruncatedPair,
    finding_changes: Vec<DiagnoseFindingChange>,
    issues: IssuesDiff,
}

#[derive(Serialize)]
struct U64Pair {
    before: Option<u64>,
    after: Option<u64>,
}

#[derive(Serialize)]
struct StringPair {
    before: Option<String>,
    after: Option<String>,
}

#[derive(Serialize)]
struct MonitorMetricDiff {
    before_high: Option<f64>,
    after_high: Option<f64>,
    delta_high: Option<f64>,
    before_missing: Option<u64>,
    after_missing: Option<u64>,
    delta_missing: Option<i64>,
}

#[derive(Serialize)]
struct MonitorSummary {
    sample_count: UsizeDelta,
    interval: U64Pair,
    duration: U64Pair,
    gpu_provider: StringPair,
    event_count: U64Delta,
    events_truncated: TruncatedPair,
    gap_slot_count: UsizeDelta,
    sample_issues: IssuesDiff,
    metrics: BTreeMap<&'static str, MonitorMetricDiff>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum TopicSummary {
    System(SystemSummary),
    Hardware(HardwareSummary),
    Drivers(DriversSummary),
    Disk(DiskSummary),
    Battery(BatterySummary),
    Performance(PerformanceSummary),
    Crash(CrashSummary),
    Network(NetworkSummary),
    Diagnose(DiagnoseSummary),
    Monitor(MonitorSummary),
}

#[derive(Serialize)]
struct TopicDiff {
    status: &'static str,
    before_id: Option<u8>,
    after_id: Option<u8>,
    before_event: Option<&'static str>,
    after_event: Option<&'static str>,
    before_recorded_utc: Option<String>,
    after_recorded_utc: Option<String>,
    before_issue: Option<String>,
    after_issue: Option<String>,
    notes: Vec<&'static str>,
    summary: Option<TopicSummary>,
}

#[derive(Serialize)]
struct TopicsMap {
    system: TopicDiff,
    hardware: TopicDiff,
    drivers: TopicDiff,
    disk: TopicDiff,
    battery: TopicDiff,
    performance: TopicDiff,
    crash: TopicDiff,
    network: TopicDiff,
    diagnose: TopicDiff,
    monitor: TopicDiff,
}

#[derive(Serialize)]
struct DiffReport {
    platform: Option<&'static str>,
    legacy_unverified: bool,
    before: SideMetadata,
    after: SideMetadata,
    warnings: Vec<&'static str>,
    limitations: Vec<&'static str>,
    guidance: GuidanceDiff,
    topics: TopicsMap,
}

struct SnapshotSelection<'a> {
    record: Option<&'a CaseRecord>,
    status: &'static str,
    multiple_used_latest: bool,
    later_attempt_failed: bool,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct GuidanceKey {
    kind: String,
    observation: String,
    hypothesis: String,
    suggestion: String,
}

struct SingleBattery {
    capacities: Vec<(&'static str, u64, u64)>,
    cycles: Option<u64>,
}

/// 入口：读取并校验两份文件，执行对比并按指定格式输出到标准输出。
pub(super) fn summary(before: &ParsedCase, after: &ParsedCase) -> io::Result<Value> {
    Ok(serde_json::to_value(build_diff(before, after)?)?)
}

pub(super) fn run(before: &Path, after: &Path, format: Format) -> io::Result<()> {
    let before_case = read_case_file(before)?;
    let after_case = read_case_file(after)?;
    let report = build_diff(&before_case, &after_case)?;
    emit(&report, format)
}

/// 核心纯逻辑对比函数。
fn build_diff(before: &ParsedCase, after: &ParsedCase) -> io::Result<DiffReport> {
    if before.platform.is_some() && after.platform.is_some() && before.platform != after.platform {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "mixed platforms",
        ));
    }
    let platform = before.platform.or(after.platform);
    let legacy_unverified = before.legacy_unverified || after.legacy_unverified;

    let mut warnings = Vec::new();
    if before.platform.is_none() || after.platform.is_none() {
        push_unique(&mut warnings, "platform_unverified");
    }
    if legacy_unverified {
        push_unique(&mut warnings, "legacy_unverified");
    }
    if let (Some(b), Some(a)) = (before.session.as_deref(), after.session.as_deref())
        && b.eq_ignore_ascii_case(a)
    {
        push_unique(&mut warnings, "same_session");
    }

    let before_meta = build_side_metadata(before)?;
    let after_meta = build_side_metadata(after)?;

    let mut selections_before = BTreeMap::new();
    let mut selections_after = BTreeMap::new();
    for kind in GUIDANCE_KINDS {
        selections_before.insert(kind, select_snapshot(&before.records, kind));
        selections_after.insert(kind, select_snapshot(&after.records, kind));
    }

    let mut limitations = Vec::new();
    // 先检查 logs 多快照与后续失败状态（不放入 topics，但需反映到顶层 limitations）。
    if let (Some(b_logs), Some(a_logs)) =
        (selections_before.get("logs"), selections_after.get("logs"))
        && (b_logs.later_attempt_failed || a_logs.later_attempt_failed)
    {
        push_unique(&mut limitations, "later_attempt_failed");
    }

    let mut topic_diffs = BTreeMap::new();
    for topic in DIFF_TOPICS {
        let b_sel = selections_before.get(topic).unwrap();
        let a_sel = selections_after.get(topic).unwrap();
        let diff = compare_topic(topic, b_sel, a_sel, &mut limitations)?;
        topic_diffs.insert(topic, diff);
    }

    let guidance = build_guidance_diff(
        &selections_before,
        &selections_after,
        &before.records,
        &after.records,
        &mut limitations,
    );

    let topics = TopicsMap {
        system: topic_diffs.remove("system").unwrap(),
        hardware: topic_diffs.remove("hardware").unwrap(),
        drivers: topic_diffs.remove("drivers").unwrap(),
        disk: topic_diffs.remove("disk").unwrap(),
        battery: topic_diffs.remove("battery").unwrap(),
        performance: topic_diffs.remove("performance").unwrap(),
        crash: topic_diffs.remove("crash").unwrap(),
        network: topic_diffs.remove("network").unwrap(),
        diagnose: topic_diffs.remove("diagnose").unwrap(),
        monitor: topic_diffs.remove("monitor").unwrap(),
    };

    Ok(DiffReport {
        platform,
        legacy_unverified,
        before: before_meta,
        after: after_meta,
        warnings,
        limitations,
        guidance,
        topics,
    })
}

fn push_unique<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

fn build_side_metadata(parsed: &ParsedCase) -> io::Result<SideMetadata> {
    let mut earliest: Option<OffsetDateTime> = None;
    let mut latest: Option<OffsetDateTime> = None;
    let mut kinds = Vec::new();
    for rec in &parsed.records {
        push_unique(&mut kinds, rec.kind.clone());
        if let Some(ts_str) = rec.recorded_utc.as_str() {
            let dt = case::timestamp(ts_str)?;
            earliest = Some(match earliest {
                Some(cur) if cur <= dt => cur,
                _ => dt,
            });
            latest = Some(match latest {
                Some(cur) if cur >= dt => cur,
                _ => dt,
            });
        }
    }
    Ok(SideMetadata {
        bundle: parsed.bundle,
        has_session: parsed.session.is_some(),
        legacy_unverified: parsed.legacy_unverified,
        platform: parsed.platform,
        record_count: parsed.records.len(),
        recorded_utc_range: UtcRange {
            earliest: earliest.map(utc).transpose()?,
            latest: latest.map(utc).transpose()?,
        },
        kinds,
    })
}

fn select_snapshot<'a>(records: &'a [CaseRecord], kind: &str) -> SnapshotSelection<'a> {
    let all_indices: Vec<usize> = records
        .iter()
        .enumerate()
        .filter_map(|(idx, r)| (r.kind == kind).then_some(idx))
        .collect();
    let completed_indices: Vec<usize> = all_indices
        .iter()
        .copied()
        .filter(|&idx| records[idx].event == "completed")
        .collect();
    if let Some(&last_completed) = completed_indices.last() {
        let multiple_used_latest = completed_indices.len() > 1;
        let later_attempt_failed = all_indices.iter().any(|&idx| {
            idx > last_completed && matches!(records[idx].event, "failed" | "cancelled")
        });
        SnapshotSelection {
            record: Some(&records[last_completed]),
            status: "completed",
            multiple_used_latest,
            later_attempt_failed,
        }
    } else if let Some(&last_any) = all_indices.last() {
        SnapshotSelection {
            record: Some(&records[last_any]),
            status: records[last_any].event,
            multiple_used_latest: false,
            later_attempt_failed: false,
        }
    } else {
        SnapshotSelection {
            record: None,
            status: "missing",
            multiple_used_latest: false,
            later_attempt_failed: false,
        }
    }
}

fn combine_topic_status(before: &'static str, after: &'static str) -> &'static str {
    match (before, after) {
        ("completed", "completed") => "compared",
        ("completed", "missing") => "before_only",
        ("missing", "completed") => "after_only",
        ("failed" | "cancelled", "completed" | "missing") => "before_failed",
        ("completed" | "missing", "failed" | "cancelled") => "after_failed",
        ("failed" | "cancelled", "failed" | "cancelled") => "both_failed",
        _ => "both_missing",
    }
}

fn extract_record_issue(record: Option<&CaseRecord>) -> Option<String> {
    let rec = record?;
    let s = rec.data.get("issue")?.as_str()?;
    Some(case::reason(s).to_string())
}

fn has_topic_issues(topic: &str, record: Option<&CaseRecord>) -> bool {
    let Some(rec) = record else {
        return false;
    };
    if rec.data.get("issue").and_then(Value::as_str).is_some() {
        return true;
    }
    if rec
        .data
        .get("issues")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty())
    {
        return true;
    }
    if topic == "diagnose"
        && rec
            .data
            .get("coverage")
            .and_then(|c| c.get("issues"))
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
    {
        return true;
    }
    if topic == "monitor" && rec.event == "completed" {
        if let Some(samples) = rec.data.get("samples").and_then(Value::as_array)
            && samples
                .iter()
                .any(|s| s.get("issue").and_then(Value::as_str).is_some())
        {
            return true;
        }
        if let Some(tl) = rec.performance_timeline.as_ref() {
            if tl.get("events_truncated") == Some(&Value::Bool(true)) {
                return true;
            }
            if tl
                .get("gap_slots")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
            {
                return true;
            }
        }
    }
    false
}

fn compare_topic(
    topic: &str,
    before: &SnapshotSelection<'_>,
    after: &SnapshotSelection<'_>,
    limitations: &mut Vec<&'static str>,
) -> io::Result<TopicDiff> {
    let status = combine_topic_status(before.status, after.status);
    let mut notes = Vec::new();

    if before.multiple_used_latest || after.multiple_used_latest {
        push_unique(&mut notes, "multiple_snapshots_used_latest");
        push_unique(limitations, "multiple_snapshots_used_latest");
    }
    if before.later_attempt_failed || after.later_attempt_failed {
        push_unique(&mut notes, "later_attempt_failed");
        push_unique(limitations, "later_attempt_failed");
    }
    if matches!(
        status,
        "before_only" | "after_only" | "before_failed" | "after_failed" | "both_failed"
    ) {
        push_unique(limitations, "incomplete_topic_coverage");
    }
    if has_topic_issues(topic, before.record) || has_topic_issues(topic, after.record) {
        push_unique(&mut notes, "topic_issues_present");
        push_unique(limitations, "topic_issues_present");
    }

    let summary = if status == "compared" {
        let b_rec = before.record.unwrap();
        let a_rec = after.record.unwrap();
        Some(match topic {
            "system" => TopicSummary::System(compare_system(&b_rec.data, &a_rec.data)?),
            "hardware" => TopicSummary::Hardware(compare_hardware(&b_rec.data, &a_rec.data)),
            "drivers" => TopicSummary::Drivers(compare_drivers(&b_rec.data, &a_rec.data)),
            "disk" => TopicSummary::Disk(compare_disk(
                &b_rec.data,
                &a_rec.data,
                &mut notes,
                limitations,
            )),
            "battery" => TopicSummary::Battery(compare_battery(
                &b_rec.data,
                &a_rec.data,
                &mut notes,
                limitations,
            )),
            "performance" => {
                push_unique(&mut notes, "single_snapshot_only");
                push_unique(limitations, "single_snapshot_only");
                TopicSummary::Performance(compare_performance(&b_rec.data, &a_rec.data))
            }
            "crash" => {
                let summary = compare_crash(&b_rec.data, &a_rec.data)?;
                if (b_rec.data["bugchecks"].is_array() && summary.bugcheck_count.before.is_none())
                    || (a_rec.data["bugchecks"].is_array()
                        && summary.bugcheck_count.after.is_none())
                {
                    push_unique(&mut notes, "bugchecks_incomplete");
                    push_unique(limitations, "bugchecks_incomplete");
                }
                TopicSummary::Crash(summary)
            }
            "network" => TopicSummary::Network(compare_network(&b_rec.data, &a_rec.data)),
            "diagnose" => TopicSummary::Diagnose(compare_diagnose(
                &b_rec.data,
                &a_rec.data,
                &mut notes,
                limitations,
            )?),
            "monitor" => {
                let matched = b_rec.data["interval"] == a_rec.data["interval"]
                    && b_rec.data["duration"] == a_rec.data["duration"];
                if !matched {
                    push_unique(&mut notes, "monitor_plan_mismatch");
                    push_unique(limitations, "monitor_plan_mismatch");
                }
                TopicSummary::Monitor(compare_monitor(b_rec, a_rec, matched))
            }
            _ => unreachable!(),
        })
    } else {
        // 即使单侧缺失，只要另一侧为 completed performance，也标记 single_snapshot_only
        if topic == "performance" && (before.status == "completed" || after.status == "completed") {
            push_unique(&mut notes, "single_snapshot_only");
            push_unique(limitations, "single_snapshot_only");
        }
        None
    };

    Ok(TopicDiff {
        status,
        before_id: before.record.map(|r| r.id),
        after_id: after.record.map(|r| r.id),
        before_event: before.record.map(|r| r.event),
        after_event: after.record.map(|r| r.event),
        before_recorded_utc: before
            .record
            .and_then(|r| r.recorded_utc.as_str().map(str::to_string)),
        after_recorded_utc: after
            .record
            .and_then(|r| r.recorded_utc.as_str().map(str::to_string)),
        before_issue: extract_record_issue(before.record),
        after_issue: extract_record_issue(after.record),
        notes,
        summary,
    })
}

fn i64_delta(before: Option<u64>, after: Option<u64>) -> Option<i64> {
    let (Some(b), Some(a)) = (before, after) else {
        return None;
    };
    i64::try_from(i128::from(a) - i128::from(b)).ok()
}

fn usize_delta(before: usize, after: usize) -> i64 {
    i64::try_from(i128::from(after as u64) - i128::from(before as u64)).unwrap_or(0)
}

fn u64_delta_struct(before: Option<u64>, after: Option<u64>) -> U64Delta {
    U64Delta {
        before,
        after,
        delta: i64_delta(before, after),
    }
}

fn f64_delta_val(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    let (Some(b), Some(a)) = (before, after) else {
        return None;
    };
    if !b.is_finite() || !a.is_finite() {
        return None;
    }
    let d = a - b;
    d.is_finite().then_some(d)
}

fn f64_delta_struct(before: Option<f64>, after: Option<f64>) -> F64Delta {
    let b = before.filter(|v| v.is_finite());
    let a = after.filter(|v| v.is_finite());
    F64Delta {
        before: b,
        after: a,
        delta: f64_delta_val(b, a),
    }
}

fn collect_issues_set(data: &Value, include_coverage: bool) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    if let Some(s) = data.get("issue").and_then(Value::as_str) {
        set.insert(case::reason(s).to_string());
    }
    if let Some(arr) = data.get("issues").and_then(Value::as_array) {
        for item in arr {
            if let Some(s) = item.as_str() {
                set.insert(case::reason(s).to_string());
            }
        }
    }
    if include_coverage
        && let Some(arr) = data
            .get("coverage")
            .and_then(|c| c.get("issues"))
            .and_then(Value::as_array)
    {
        for item in arr {
            if let Some(s) = item.as_str() {
                set.insert(case::reason(s).to_string());
            }
        }
    }
    set
}

fn build_issues_diff(before_set: BTreeSet<String>, after_set: BTreeSet<String>) -> IssuesDiff {
    let added: Vec<String> = after_set.difference(&before_set).cloned().collect();
    let removed: Vec<String> = before_set.difference(&after_set).cloned().collect();
    IssuesDiff {
        before: before_set.into_iter().collect(),
        after: after_set.into_iter().collect(),
        added,
        removed,
    }
}

fn build_set_diff(before_set: BTreeSet<String>, after_set: BTreeSet<String>) -> SetDiff {
    let added: Vec<String> = after_set.difference(&before_set).cloned().collect();
    let removed: Vec<String> = before_set.difference(&after_set).cloned().collect();
    SetDiff {
        before: before_set.into_iter().collect(),
        after: after_set.into_iter().collect(),
        added,
        removed,
    }
}

fn safe_version_field(data: &Value, key: &str) -> Option<String> {
    data.get(key)
        .and_then(Value::as_str)
        .and_then(hardware::version)
        .map(str::to_string)
}

fn version_change(before: &Value, after: &Value, key: &str) -> StringChange {
    let b = safe_version_field(before, key);
    let a = safe_version_field(after, key);
    let changed = match (&b, &a) {
        (Some(bv), Some(av)) => Some(bv != av),
        _ => None,
    };
    StringChange {
        before: b,
        after: a,
        changed,
    }
}

fn timestamp_change(before: &Value, after: &Value, key: &str) -> io::Result<StringChange> {
    let parse_one = |v: &Value| -> io::Result<Option<(OffsetDateTime, String)>> {
        let Some(raw) = v.get(key).and_then(Value::as_str) else {
            return Ok(None);
        };
        let dt = case::timestamp(raw)?;
        Ok(Some((dt, utc(dt)?)))
    };
    let b = parse_one(before)?;
    let a = parse_one(after)?;
    let changed = match (&b, &a) {
        (Some((bt, _)), Some((at, _))) => Some(bt != at),
        _ => None,
    };
    Ok(StringChange {
        before: b.map(|(_, s)| s),
        after: a.map(|(_, s)| s),
        changed,
    })
}

fn reboot_likely(before: &Value, after: &Value) -> bool {
    let read = |v: &Value| v.as_str().and_then(|s| case::timestamp(s).ok());
    let (Some(old), Some(start), Some(new), Some(end)) = (
        read(&before["boot_utc"]),
        read(&before["collected_utc"]),
        read(&after["boot_utc"]),
        read(&after["collected_utc"]),
    ) else {
        return false;
    };
    // Both collection times must come from the device, allowing for second-level rounding.
    old <= start && new - start > time::Duration::SECOND && new <= end
}

fn compare_system(before: &Value, after: &Value) -> io::Result<SystemSummary> {
    Ok(SystemSummary {
        reboot_likely: reboot_likely(before, after),
        boot_utc: timestamp_change(before, after, "boot_utc")?,
        version: version_change(before, after, "version"),
        build: version_change(before, after, "build"),
        firmware: version_change(before, after, "firmware"),
        issues: build_issues_diff(
            collect_issues_set(before, false),
            collect_issues_set(after, false),
        ),
    })
}

fn collect_products(data: &Value, key: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    if let Some(arr) = data.get(key).and_then(Value::as_array) {
        for item in arr {
            if let Some(raw) = item
                .as_str()
                .or_else(|| item.get("model").and_then(Value::as_str))
                && let Some(clean) = hardware::product(raw)
            {
                set.insert(clean.to_string());
            }
        }
    }
    set
}

fn compare_hardware(before: &Value, after: &Value) -> HardwareSummary {
    HardwareSummary {
        memory_bytes: u64_delta_struct(
            before.get("memory_bytes").and_then(Value::as_u64),
            after.get("memory_bytes").and_then(Value::as_u64),
        ),
        os_version: version_change(before, after, "os_version"),
        cpu: build_set_diff(
            collect_products(before, "cpu"),
            collect_products(after, "cpu"),
        ),
        gpu: build_set_diff(
            collect_products(before, "gpu"),
            collect_products(after, "gpu"),
        ),
        issues: build_issues_diff(
            collect_issues_set(before, false),
            collect_issues_set(after, false),
        ),
    }
}

fn allowed_driver_class(s: &str) -> String {
    match s {
        "DISPLAY" | "NET" | "MEDIA" | "HDC" | "SCSIADAPTER" | "DISKDRIVE" | "BLUETOOTH" | "USB"
        | "OTHER" => s.to_string(),
        _ => "other".to_string(),
    }
}

fn collect_problem_counts(data: &Value) -> BTreeMap<(String, u64), usize> {
    let mut map = BTreeMap::new();
    if let Some(arr) = data.get("problems").and_then(Value::as_array) {
        for item in arr {
            let class = item
                .get("class")
                .and_then(Value::as_str)
                .map(allowed_driver_class)
                .unwrap_or_else(|| "other".to_string());
            if let Some(code) = item.get("code").and_then(Value::as_u64) {
                *map.entry((class, code)).or_insert(0) += 1;
            }
        }
    }
    map
}

fn drivers_complete(data: &Value) -> bool {
    data["problems"].as_array().is_some_and(|rows| {
        data["problem_count"]
            .as_u64()
            .is_none_or(|n| n == rows.len() as u64)
            && rows
                .iter()
                .all(|r| r["class"].is_string() && r["code"].is_u64())
    }) && data["truncated"] != true
        && collect_issues_set(data, true).is_empty()
}

fn compare_drivers(before: &Value, after: &Value) -> DriversSummary {
    let b_map = collect_problem_counts(before);
    let a_map = collect_problem_counts(after);
    let mut keys = BTreeSet::new();
    keys.extend(b_map.keys().cloned());
    keys.extend(a_map.keys().cloned());
    let mut problem_changes = Vec::new();
    let b_ok = drivers_complete(before);
    let a_ok = drivers_complete(after);
    for (class, code) in keys {
        let bc = b_map.get(&(class.clone(), code)).copied().unwrap_or(0);
        let ac = a_map.get(&(class.clone(), code)).copied().unwrap_or(0);
        problem_changes.push(DriverProblemChange {
            class,
            code,
            before_count: b_ok.then_some(bc),
            after_count: a_ok.then_some(ac),
            delta: (b_ok && a_ok).then(|| usize_delta(bc, ac)),
        });
    }
    DriversSummary {
        problem_count: u64_delta_struct(
            before.get("problem_count").and_then(Value::as_u64),
            after.get("problem_count").and_then(Value::as_u64),
        ),
        loaded_count: u64_delta_struct(
            before.get("loaded_count").and_then(Value::as_u64),
            after.get("loaded_count").and_then(Value::as_u64),
        ),
        problem_changes,
        issues: build_issues_diff(
            collect_issues_set(before, false),
            collect_issues_set(after, false),
        ),
    }
}

fn is_low_space(bytes: u64, free_bytes: u64) -> bool {
    bytes > 0 && free_bytes.saturating_mul(10) < bytes
}

fn disk_volume_stats(data: &Value) -> (Option<usize>, Option<usize>) {
    let volumes = match data["volumes"].as_array() {
        Some(rows) if rows.is_empty() => return (None, None),
        Some(rows) => rows.as_slice(),
        None if data["system_volume_bytes"].is_u64() => std::slice::from_ref(data),
        None => return (None, None),
    };
    let low = volumes
        .iter()
        .map(|v| {
            let bytes = v["bytes"]
                .as_u64()
                .or_else(|| v["system_volume_bytes"].as_u64())?;
            let free = v["free_bytes"].as_u64()?;
            (bytes > 0 && free <= bytes).then(|| usize::from(is_low_space(bytes, free)))
        })
        .sum();
    (Some(volumes.len()), low)
}

fn disk_health_counts(data: &Value) -> Option<HealthCounts> {
    let disks = data["disks"].as_array()?;
    if disks.is_empty()
        || collect_issues_set(data, false)
            .iter()
            .any(|i| i.starts_with("health_"))
    {
        return None;
    }
    let mut counts = HealthCounts::default();
    for d in disks {
        match d["health"].as_str() {
            Some("Healthy") => counts.healthy += 1,
            Some("Warning") => counts.warning += 1,
            Some("Unhealthy") => counts.unhealthy += 1,
            _ => counts.unknown += 1,
        }
    }
    Some(counts)
}

fn opt_usize_delta(before: Option<usize>, after: Option<usize>) -> OptUsizeDelta {
    OptUsizeDelta {
        before,
        after,
        delta: before.zip(after).map(|(b, a)| usize_delta(b, a)),
    }
}

fn disk_smart_anomaly_count(data: &Value) -> Option<usize> {
    if collect_issues_set(data, false)
        .iter()
        .any(|i| i.starts_with("smart_"))
        || data["truncated"] == true
    {
        return None;
    }
    if let Some(values) = data["smart_predict_failure"].as_array() {
        // The Windows collector returns at most 16 predictions.
        if values.is_empty() || values.len() >= 16 || !values.iter().all(Value::is_boolean) {
            return None;
        }
        return Some(values.iter().filter(|v| **v == true).count());
    }
    match data["smart_status"].as_str() {
        Some("Failing") => Some(1),
        Some("Verified") => Some(0),
        _ => {
            let disks = data["physical_disks"].as_array()?;
            if disks.is_empty() {
                return None;
            }
            disks
                .iter()
                .map(|d| d["smart_predict_failure"].as_bool().map(usize::from))
                .sum()
        }
    }
}

fn extract_system_volume(data: &Value) -> Option<(u64, u64)> {
    if let Some(vols) = data.get("volumes").and_then(Value::as_array) {
        let mut sys_vols = vols
            .iter()
            .filter(|v| v.get("system") == Some(&Value::Bool(true)));
        let first = sys_vols.next()?;
        if sys_vols.next().is_some() {
            return None;
        }
        let bytes = first
            .get("bytes")
            .and_then(Value::as_u64)
            .filter(|&b| b > 0)?;
        let free = first.get("free_bytes").and_then(Value::as_u64)?;
        Some((bytes, free))
    } else {
        let bytes = data
            .get("system_volume_bytes")
            .and_then(Value::as_u64)
            .filter(|&b| b > 0)?;
        let free = data.get("free_bytes").and_then(Value::as_u64)?;
        Some((bytes, free))
    }
}

fn compare_disk(
    before: &Value,
    after: &Value,
    notes: &mut Vec<&'static str>,
    limitations: &mut Vec<&'static str>,
) -> DiskSummary {
    let (b_vols, b_low) = disk_volume_stats(before);
    let (a_vols, a_low) = disk_volume_stats(after);
    let b_smart = disk_smart_anomaly_count(before);
    let a_smart = disk_smart_anomaly_count(after);

    let b_sys = extract_system_volume(before);
    let a_sys = extract_system_volume(after);
    let (paired, b_bytes, a_bytes, b_free, a_free, free_delta) = match (b_sys, a_sys) {
        (Some((bt, bf)), Some((at, af))) => (
            true,
            Some(bt),
            Some(at),
            Some(bf),
            Some(af),
            i64_delta(Some(bf), Some(af)),
        ),
        _ => {
            push_unique(notes, "disk_volumes_unpaired");
            push_unique(limitations, "disk_volumes_unpaired");
            (false, None, None, None, None, None)
        }
    };

    DiskSummary {
        volume_count: opt_usize_delta(b_vols, a_vols),
        low_space_volume_count: opt_usize_delta(b_low, a_low),
        health_counts: HealthCountsPair {
            before: disk_health_counts(before),
            after: disk_health_counts(after),
        },
        smart_anomaly_count: opt_usize_delta(b_smart, a_smart),
        system_volume_paired: paired,
        system_volume_bytes_before: b_bytes,
        system_volume_bytes_after: a_bytes,
        system_volume_free_bytes_before: b_free,
        system_volume_free_bytes_after: a_free,
        system_volume_free_bytes_delta: free_delta,
        issues: build_issues_diff(
            collect_issues_set(before, false),
            collect_issues_set(after, false),
        ),
    }
}

fn read_single_u64(obj: &Value, key: &str) -> Option<u64> {
    let v = obj.get(key)?;
    if let Some(n) = v.as_u64() {
        Some(n)
    } else if let Some(arr) = v.as_array()
        && arr.len() == 1
    {
        arr[0].as_u64()
    } else {
        None
    }
}

fn extract_single_battery_fields(obj: &Value) -> SingleBattery {
    let mut capacities = Vec::new();
    for unit in BATTERY_UNITS {
        let d_key = format!("design_{unit}");
        let f_key = format!("full_{unit}");
        if let (Some(d), Some(f)) = (read_single_u64(obj, &d_key), read_single_u64(obj, &f_key))
            && d > 0
            && f > 0
        {
            capacities.push((unit, d, f));
        }
    }
    SingleBattery {
        capacities,
        cycles: read_single_u64(obj, "cycles"),
    }
}

fn inspect_battery_side(data: &Value) -> (bool, usize, Option<SingleBattery>) {
    let has_partial = data.get("issue").and_then(Value::as_str) == Some("battery_links_partial")
        || data
            .get("issues")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter()
                    .any(|v| v.as_str() == Some("battery_links_partial"))
            });

    let mut max_arr_len = 0usize;
    for key in BATTERY_ROOT_ARRAY_FIELDS {
        if let Some(arr) = data.get(key).and_then(Value::as_array) {
            max_arr_len = max_arr_len.max(arr.len());
        }
    }

    if let Some(batteries) = data.get("batteries").and_then(Value::as_array) {
        if batteries.len() > 1 || max_arr_len > 1 {
            return (has_partial, batteries.len().max(max_arr_len), None);
        }
        if batteries.len() == 1 {
            let single = (!has_partial).then(|| extract_single_battery_fields(&batteries[0]));
            return (has_partial, 1, single);
        }
        return (has_partial, max_arr_len, None);
    }

    if max_arr_len > 1 {
        return (has_partial, max_arr_len, None);
    }
    let has_any_metric = BATTERY_ROOT_ARRAY_FIELDS
        .iter()
        .any(|key| read_single_u64(data, key).is_some());
    if has_any_metric {
        let single = (!has_partial).then(|| extract_single_battery_fields(data));
        (has_partial, 1, single)
    } else {
        (has_partial, 0, None)
    }
}

fn battery_health_percent(design: u64, full: u64) -> Option<f64> {
    if design == 0 {
        return None;
    }
    let pct = ((full as f64 / design as f64) * 10000.0).round() / 100.0;
    pct.is_finite().then_some(pct)
}

fn compare_battery(
    before: &Value,
    after: &Value,
    notes: &mut Vec<&'static str>,
    limitations: &mut Vec<&'static str>,
) -> BatterySummary {
    let (b_partial, b_count, b_single) = inspect_battery_side(before);
    let (a_partial, a_count, a_single) = inspect_battery_side(after);

    let matched = if !b_partial
        && !a_partial
        && b_count == 1
        && a_count == 1
        && let (Some(b_bat), Some(a_bat)) = (b_single, a_single)
    {
        BATTERY_UNITS.iter().find_map(|&unit| {
            let (_, bd, bf) = b_bat.capacities.iter().find(|(u, _, _)| *u == unit)?;
            let (_, ad, af) = a_bat.capacities.iter().find(|(u, _, _)| *u == unit)?;
            Some((unit, *bd, *bf, b_bat.cycles, *ad, *af, a_bat.cycles))
        })
    } else {
        None
    };

    if let Some((unit, bd, bf, b_cyc, ad, af, a_cyc)) = matched {
        let b_pct = battery_health_percent(bd, bf);
        let a_pct = battery_health_percent(ad, af);
        let pct_delta = match (b_pct, a_pct) {
            (Some(bp), Some(ap)) => {
                let d = ((ap - bp) * 100.0).round() / 100.0;
                d.is_finite().then_some(d)
            }
            _ => None,
        };
        let (cycles_before, cycles_after, cycles_delta) = match (b_cyc, a_cyc) {
            (Some(bc), Some(ac)) => (Some(bc), Some(ac), i64_delta(Some(bc), Some(ac))),
            _ => (b_cyc, a_cyc, None),
        };
        BatterySummary {
            paired: true,
            unit: Some(unit),
            before_count: b_count,
            after_count: a_count,
            design_before: Some(bd),
            design_after: Some(ad),
            full_before: Some(bf),
            full_after: Some(af),
            full_delta: i64_delta(Some(bf), Some(af)),
            health_percent_before: b_pct,
            health_percent_after: a_pct,
            health_percent_delta: pct_delta,
            cycles_before,
            cycles_after,
            cycles_delta,
            issues: build_issues_diff(
                collect_issues_set(before, false),
                collect_issues_set(after, false),
            ),
        }
    } else {
        push_unique(notes, "battery_unpaired");
        push_unique(limitations, "battery_unpaired");
        BatterySummary {
            paired: false,
            unit: None,
            before_count: b_count,
            after_count: a_count,
            design_before: None,
            design_after: None,
            full_before: None,
            full_after: None,
            full_delta: None,
            health_percent_before: None,
            health_percent_after: None,
            health_percent_delta: None,
            cycles_before: None,
            cycles_after: None,
            cycles_delta: None,
            issues: build_issues_diff(
                collect_issues_set(before, false),
                collect_issues_set(after, false),
            ),
        }
    }
}

fn compare_performance(before: &Value, after: &Value) -> PerformanceSummary {
    PerformanceSummary {
        single_snapshot_only: true,
        cpu_percent: f64_delta_struct(
            before.get("cpu_percent").and_then(Value::as_f64),
            after.get("cpu_percent").and_then(Value::as_f64),
        ),
        total_memory_bytes: u64_delta_struct(
            before.get("total_memory_bytes").and_then(Value::as_u64),
            after.get("total_memory_bytes").and_then(Value::as_u64),
        ),
        available_memory_bytes: u64_delta_struct(
            before.get("available_memory_bytes").and_then(Value::as_u64),
            after.get("available_memory_bytes").and_then(Value::as_u64),
        ),
        used_memory_bytes_approx: u64_delta_struct(
            before
                .get("used_memory_bytes_approx")
                .and_then(Value::as_u64),
            after
                .get("used_memory_bytes_approx")
                .and_then(Value::as_u64),
        ),
        disk_bytes_per_second: f64_delta_struct(
            before.get("disk_bytes_per_second").and_then(Value::as_f64),
            after.get("disk_bytes_per_second").and_then(Value::as_f64),
        ),
        first_disk_mb_per_second: f64_delta_struct(
            before
                .get("first_disk_mb_per_second")
                .and_then(Value::as_f64),
            after
                .get("first_disk_mb_per_second")
                .and_then(Value::as_f64),
        ),
        issues: build_issues_diff(
            collect_issues_set(before, false),
            collect_issues_set(after, false),
        ),
    }
}

fn bugcheck_count(data: &Value) -> Option<usize> {
    let count = data["bugchecks"].as_array()?.len();
    // Older snapshots stop at 16 without a lookahead flag.
    if count > 16
        || data["bugchecks_truncated"] == true
        || (count == 16 && data["bugchecks_truncated"] != false)
        || collect_issues_set(data, false).iter().any(|i| {
            matches!(
                i.as_str(),
                "bugchecks_limit" | "events_unavailable" | "events_access_denied"
            )
        })
    {
        return None;
    }
    Some(count)
}

fn compare_crash(before: &Value, after: &Value) -> io::Result<CrashSummary> {
    Ok(CrashSummary {
        bugcheck_count: opt_usize_delta(bugcheck_count(before), bugcheck_count(after)),
        minidump_count: u64_delta_struct(
            before.get("minidump_count").and_then(Value::as_u64),
            after.get("minidump_count").and_then(Value::as_u64),
        ),
        memory_dump_present: BoolPair {
            before: before.get("memory_dump_present").and_then(Value::as_bool),
            after: after.get("memory_dump_present").and_then(Value::as_bool),
        },
        unix_crash_count: u64_delta_struct(
            before.get("count").and_then(Value::as_u64),
            after.get("count").and_then(Value::as_u64),
        ),
        latest_modified_utc: timestamp_change(before, after, "latest_modified_utc")?,
        issues: build_issues_diff(
            collect_issues_set(before, false),
            collect_issues_set(after, false),
        ),
    })
}

fn bool_change(before: &Value, after: &Value, key: &str) -> BoolChange {
    let b = before.get(key).and_then(Value::as_bool);
    let a = after.get(key).and_then(Value::as_bool);
    let changed = match (b, a) {
        (Some(bv), Some(av)) => Some(bv != av),
        _ => None,
    };
    BoolChange {
        before: b,
        after: a,
        changed,
    }
}

fn compare_network(before: &Value, after: &Value) -> NetworkSummary {
    let count = |key: &str| u64_delta_struct(before[key].as_u64(), after[key].as_u64());
    NetworkSummary {
        gateway_configured: bool_change(before, after, "gateway_configured"),
        dns_configured: bool_change(before, after, "dns_configured"),
        ipv4_gateway_configured: bool_change(before, after, "ipv4_gateway_configured"),
        ipv6_gateway_configured: bool_change(before, after, "ipv6_gateway_configured"),
        ipv4_dns_configured: bool_change(before, after, "ipv4_dns_configured"),
        ipv6_dns_configured: bool_change(before, after, "ipv6_dns_configured"),
        interface_count: count("interface_count"),
        ipv4_count: count("ipv4_count"),
        ipv6_count: count("ipv6_count"),
        private_ipv4_count: count("private_ipv4_count"),
        link_local_ipv4_count: count("link_local_ipv4_count"),
        link_local_ipv6_count: count("link_local_ipv6_count"),
        issues: build_issues_diff(
            collect_issues_set(before, false),
            collect_issues_set(after, false),
        ),
    }
}

type FindingAggMap = BTreeMap<(String, u64), (u64, Option<(OffsetDateTime, String)>)>;

fn aggregate_diagnose_findings(data: &Value) -> io::Result<FindingAggMap> {
    let mut map: FindingAggMap = BTreeMap::new();
    if let Some(arr) = data.get("findings").and_then(Value::as_array) {
        for item in arr {
            let source = item
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("other")
                .to_string();
            let Some(id) = item.get("id").and_then(Value::as_u64) else {
                continue;
            };
            let count = item.get("count").and_then(Value::as_u64).unwrap_or(1);
            let latest = match item.get("latest_utc").and_then(Value::as_str) {
                Some(ts) => {
                    let dt = case::timestamp(ts)?;
                    Some((dt, utc(dt)?))
                }
                None => None,
            };
            let entry = map.entry((source, id)).or_insert((0, None));
            entry.0 = entry.0.saturating_add(count);
            if let Some((dt, norm)) = latest {
                let replace = match &entry.1 {
                    Some((cur_dt, _)) => dt > *cur_dt,
                    None => true,
                };
                if replace {
                    entry.1 = Some((dt, norm));
                }
            }
        }
    }
    Ok(map)
}

fn is_diagnose_truncated(data: &Value) -> bool {
    data.get("coverage")
        .and_then(|c| c.get("truncated"))
        .and_then(Value::as_bool)
        == Some(true)
        || data.get("timeline_truncated").and_then(Value::as_bool) == Some(true)
}

fn events_complete(data: &Value) -> bool {
    let issues = collect_issues_set(data, true);
    // Older collectors also set coverage.truncated when only the driver list was capped.
    data["truncated"] != true
        && (data["coverage"]["truncated"] != true || issues.contains("drivers_limit"))
        && issues.iter().all(|i| {
            matches!(
                i.as_str(),
                "drivers_limit"
                    | "drivers_unavailable"
                    | "gpu_unavailable"
                    | "system_unavailable"
                    | "message_unavailable"
                    | "timeline_limit"
            )
        })
}

fn diagnosis_scope(data: &Value) -> Option<(&str, time::Duration)> {
    let c = &data["coverage"];
    let source = c["source"].as_str()?;
    if !matches!(source, "system" | "kernel") {
        return None;
    }
    let read = |v: &Value| case::timestamp(v.as_str()?).ok();
    let (start, end) = if c.get("from").is_some() || c.get("to").is_some() {
        (read(&c["from"])?, read(&c["to"])?)
    } else {
        (read(&data["start_utc"])?, read(&data["end_utc"])?)
    };
    (end > start).then_some((source, end - start))
}

fn same_diagnosis_scope(before: &Value, after: &Value) -> bool {
    diagnosis_scope(before).is_some_and(|scope| Some(scope) == diagnosis_scope(after))
}

fn driver_total(data: &Value) -> Option<u64> {
    if collect_issues_set(data, true).iter().any(|i| {
        matches!(
            i.as_str(),
            "drivers_limit" | "drivers_unavailable" | "collection_timed_out"
        )
    }) {
        return None;
    }
    data["driver_count"]
        .as_u64()
        .or_else(|| data["coverage"]["driver_count"].as_u64())
}

fn compare_diagnose(
    before: &Value,
    after: &Value,
    notes: &mut Vec<&'static str>,
    limitations: &mut Vec<&'static str>,
) -> io::Result<DiagnoseSummary> {
    let comparable = same_diagnosis_scope(before, after);
    if !comparable {
        push_unique(notes, "diagnose_scope_mismatch");
        push_unique(limitations, "diagnose_scope_mismatch");
    }
    let b_map = aggregate_diagnose_findings(before)?;
    let a_map = aggregate_diagnose_findings(after)?;
    let mut keys = BTreeSet::new();
    keys.extend(b_map.keys().cloned());
    keys.extend(a_map.keys().cloned());

    let mut finding_changes = Vec::new();
    let b_ok = events_complete(before);
    let a_ok = events_complete(after);
    for (source, id) in keys {
        let (bc, bt) = b_map
            .get(&(source.clone(), id))
            .cloned()
            .unwrap_or((0, None));
        let (ac, at) = a_map
            .get(&(source.clone(), id))
            .cloned()
            .unwrap_or((0, None));
        finding_changes.push(DiagnoseFindingChange {
            source,
            id,
            before_count: b_ok.then_some(bc),
            after_count: a_ok.then_some(ac),
            delta: i64_delta((b_ok && comparable).then_some(bc), a_ok.then_some(ac)),
            before_latest_utc: bt.map(|(_, s)| s),
            after_latest_utc: at.map(|(_, s)| s),
        });
    }

    let b_trunc = is_diagnose_truncated(before);
    let a_trunc = is_diagnose_truncated(after);
    if b_trunc || a_trunc {
        push_unique(notes, "diagnose_truncated");
        push_unique(limitations, "diagnose_truncated");
    }

    let events = |d: &Value| {
        d["event_count"]
            .as_u64()
            .or_else(|| d["coverage"]["count"].as_u64())
    };
    let mut event_count = u64_delta_struct(
        events(before).filter(|_| b_ok),
        events(after).filter(|_| a_ok),
    );
    if !comparable {
        event_count.delta = None;
    }
    Ok(DiagnoseSummary {
        event_count,
        driver_count: u64_delta_struct(driver_total(before), driver_total(after)),
        truncated: TruncatedPair {
            before: b_trunc,
            after: a_trunc,
        },
        finding_changes,
        issues: build_issues_diff(
            collect_issues_set(before, true),
            collect_issues_set(after, true),
        ),
    })
}

fn collect_monitor_sample_issues(data: &Value) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    if let Some(samples) = data.get("samples").and_then(Value::as_array) {
        for sample in samples {
            if let Some(s) = sample.get("issue").and_then(Value::as_str) {
                let normalized = if s == "missed_slot" {
                    "missed_slot"
                } else {
                    case::reason(s)
                };
                set.insert(normalized.to_string());
            }
        }
    }
    set
}

fn compare_monitor(before: &CaseRecord, after: &CaseRecord, matched: bool) -> MonitorSummary {
    let b_samples = before
        .data
        .get("samples")
        .and_then(Value::as_array)
        .map_or(0, |a| a.len());
    let a_samples = after
        .data
        .get("samples")
        .and_then(Value::as_array)
        .map_or(0, |a| a.len());

    let b_tl = before.performance_timeline.as_ref();
    let a_tl = after.performance_timeline.as_ref();

    let b_events = b_tl
        .and_then(|t| t.get("event_count"))
        .and_then(Value::as_u64);
    let a_events = a_tl
        .and_then(|t| t.get("event_count"))
        .and_then(Value::as_u64);

    let b_trunc = b_tl
        .and_then(|t| t.get("events_truncated"))
        .and_then(Value::as_bool)
        == Some(true);
    let a_trunc = a_tl
        .and_then(|t| t.get("events_truncated"))
        .and_then(Value::as_bool)
        == Some(true);

    let b_gaps = b_tl
        .and_then(|t| t.get("gap_slots"))
        .and_then(Value::as_array)
        .map_or(0, |a| a.len());
    let a_gaps = a_tl
        .and_then(|t| t.get("gap_slots"))
        .and_then(Value::as_array)
        .map_or(0, |a| a.len());

    let mut metrics = BTreeMap::new();
    for key in MONITOR_METRIC_KEYS {
        let bm = b_tl.and_then(|t| t.get("metrics")).and_then(|m| m.get(key));
        let am = a_tl.and_then(|t| t.get("metrics")).and_then(|m| m.get(key));
        let b_high = bm
            .and_then(|m| m.get("max"))
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite());
        let a_high = am
            .and_then(|m| m.get("max"))
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite());
        let b_missing = bm.and_then(|m| m.get("missing")).and_then(Value::as_u64);
        let a_missing = am.and_then(|m| m.get("missing")).and_then(Value::as_u64);
        metrics.insert(
            key,
            MonitorMetricDiff {
                before_high: b_high,
                after_high: a_high,
                delta_high: f64_delta_val(b_high.filter(|_| matched), a_high),
                before_missing: b_missing,
                after_missing: a_missing,
                delta_missing: i64_delta(b_missing.filter(|_| matched), a_missing),
            },
        );
    }

    MonitorSummary {
        sample_count: UsizeDelta {
            before: b_samples,
            after: a_samples,
            delta: usize_delta(b_samples, a_samples),
        },
        interval: U64Pair {
            before: before.data.get("interval").and_then(Value::as_u64),
            after: after.data.get("interval").and_then(Value::as_u64),
        },
        duration: U64Pair {
            before: before.data.get("duration").and_then(Value::as_u64),
            after: after.data.get("duration").and_then(Value::as_u64),
        },
        gpu_provider: StringPair {
            before: before
                .data
                .get("gpu_provider")
                .and_then(Value::as_str)
                .map(str::to_string),
            after: after
                .data
                .get("gpu_provider")
                .and_then(Value::as_str)
                .map(str::to_string),
        },
        event_count: u64_delta_struct(b_events, a_events),
        events_truncated: TruncatedPair {
            before: b_trunc,
            after: a_trunc,
        },
        gap_slot_count: UsizeDelta {
            before: b_gaps,
            after: a_gaps,
            delta: usize_delta(b_gaps, a_gaps),
        },
        sample_issues: build_issues_diff(
            collect_monitor_sample_issues(&before.data),
            collect_monitor_sample_issues(&after.data),
        ),
        metrics,
    }
}

fn guidance_keys(rec: &CaseRecord) -> impl Iterator<Item = GuidanceKey> + '_ {
    rec.guidance.iter().filter_map(|item| {
        Some(GuidanceKey {
            kind: rec.kind.clone(),
            observation: item["observation"].as_str()?.to_owned(),
            hypothesis: item["hypothesis"].as_str()?.to_owned(),
            suggestion: item["suggestion"].as_str()?.to_owned(),
        })
    })
}

fn insufficient(key: &GuidanceKey, data: &Value) -> bool {
    match key.kind.as_str() {
        "crash" => data["count"].is_null() && bugcheck_count(data).is_none(),
        "drivers" => !drivers_complete(data),
        "diagnose" => !events_complete(data),
        "disk" if key.observation == crate::diagnostics::advice::LOW_SPACE => {
            disk_volume_stats(data).1.is_none()
        }
        "disk" => {
            disk_smart_anomaly_count(data).is_none()
                || collect_issues_set(data, false).contains("reliability_partial")
                || disk_health_counts(data).is_none_or(|c| c.unknown > 0)
        }
        _ => false,
    }
}

fn build_guidance_diff(
    before: &BTreeMap<&'static str, SnapshotSelection<'_>>,
    after: &BTreeMap<&'static str, SnapshotSelection<'_>>,
    b_records: &[CaseRecord],
    a_records: &[CaseRecord],
    limitations: &mut Vec<&'static str>,
) -> GuidanceDiff {
    let status_for = |map: &BTreeMap<&'static str, SnapshotSelection<'_>>, kind: &str| {
        map.get(kind).map_or("missing", |s| s.status)
    };
    let make_item = |k: GuidanceKey| GuidanceDiffItem {
        before_status: status_for(before, &k.kind),
        after_status: status_for(after, &k.kind),
        kind: k.kind,
        observation: k.observation,
        hypothesis: k.hypothesis,
        suggestion: k.suggestion,
    };

    let mut new = BTreeSet::new();
    let mut persisting = BTreeSet::new();
    let mut absent = BTreeSet::new();
    let mut unknown = BTreeSet::new();
    let mut compare = |b: Option<&CaseRecord>, a: Option<&CaseRecord>| {
        let keys = |r: Option<&CaseRecord>| {
            r.into_iter()
                .flat_map(guidance_keys)
                .collect::<BTreeSet<_>>()
        };
        let left = keys(b);
        let right = keys(a);
        if let (Some(b), Some(a)) = (b, a)
            && b.kind == "diagnose"
            && b.event == "completed"
            && a.event == "completed"
            && !same_diagnosis_scope(&b.data, &a.data)
        {
            unknown.extend(left.union(&right).cloned());
            return;
        }
        persisting.extend(left.intersection(&right).cloned());
        let limited = |r: Option<&CaseRecord>, key: &GuidanceKey| {
            r.is_some_and(|r| r.event == "completed" && insufficient(key, &r.data))
        };
        for key in right.difference(&left) {
            if limited(b, key) {
                &mut unknown
            } else {
                &mut new
            }
            .insert(key.clone());
        }
        for key in left.difference(&right) {
            if limited(a, key) {
                &mut unknown
            } else {
                &mut absent
            }
            .insert(key.clone());
        }
    };
    for kind in DIFF_TOPICS {
        compare(before[kind].record, after[kind].record);
    }
    let unmatched = logs::compare(b_records, a_records, limitations, |b, a| {
        compare(Some(b), Some(a))
    });
    unknown.extend(unmatched);
    // Multiple queries can trigger the same advice. Avoid contradictory conclusions.
    unknown.extend(new.intersection(&absent).cloned());
    let uncertain = |k: &GuidanceKey| unknown.contains(k) || persisting.contains(k);
    new.retain(|k| !uncertain(k));
    absent.retain(|k| !uncertain(k));
    unknown.retain(|k| !persisting.contains(k));
    let items = |keys: BTreeSet<GuidanceKey>| keys.into_iter().map(make_item).collect();
    GuidanceDiff {
        new: items(new),
        persisting: items(persisting),
        not_observed_in_after: items(absent),
        not_comparable: items(unknown),
    }
}

fn emit(report: &DiffReport, format: Format) -> io::Result<()> {
    match format {
        Format::Summary => println!("{}", serde_json::to_string(report)?),
        Format::Markdown => print!("{}", render_markdown(report)),
    }
    Ok(())
}

fn format_utc_range(range: &UtcRange) -> String {
    match (&range.earliest, &range.latest) {
        (Some(e), Some(l)) if e == l => e.clone(),
        (Some(e), Some(l)) => format!("{e} 至 {l}"),
        _ => "未记录".to_string(),
    }
}

fn limitation_description(code: &str) -> &'static str {
    match code {
        "bugchecks_incomplete" => "BugCheck 记录可能不完整，无法比较总数",
        "logs_not_comparable" => "部分日志查询范围不同或采集不完整，无法比较",
        "multiple_snapshots_used_latest" => {
            "同一文件内存在多条已完成快照，已按顺序确定性选取最后一条已完成记录"
        }
        "later_attempt_failed" => "最后一个已完成快照之后仍存在失败或取消的采集尝试",
        "incomplete_topic_coverage" => "部分主题仅单侧存在、采集失败或被取消，无法完整对比",
        "topic_issues_present" => "至少一侧主题存在采集受限标记或采样缺口",
        "disk_volumes_unpaired" => "磁盘系统卷未能唯一配对，未计算系统卷可用空间差值",
        "battery_unpaired" => "电池未能按单块同单位唯一配对，未计算容量与健康差值",
        "single_snapshot_only" => "性能计数器为单次瞬时采样，仅供参考",
        "diagnose_truncated" => "诊断采集或时间线存在截断，请核对受限项目",
        "diagnose_scope_mismatch" => "诊断时间范围不等长、来源不同或信息不全，无法比较事件计数",
        "monitor_plan_mismatch" => "采样间隔或时长不同，无法比较峰值和缺失次数",
        _ => "存在采集或对比限制",
    }
}

fn render_markdown(report: &DiffReport) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(out, "# MendLAN 对比报告\n");
    let _ = writeln!(
        out,
        "平台 {}。修前记录 {} 项（时间范围（UTC）：{}），修后记录 {} 项（时间范围（UTC）：{}）。",
        report.platform.unwrap_or("未知"),
        report.before.record_count,
        format_utc_range(&report.before.recorded_utc_range),
        report.after.record_count,
        format_utc_range(&report.after.recorded_utc_range),
    );
    let _ = writeln!(
        out,
        "请确认两份记录来自同一设备。会话标识和平台信息无法验证设备身份。"
    );
    if report.legacy_unverified {
        let _ = writeln!(
            out,
            "\n旧版记录缺少会话标识和保存时间，无法核实是否来自同一设备。"
        );
    }
    if report.warnings.contains(&"same_session") {
        let _ = writeln!(
            out,
            "\n警告：两份文件具有相同的会话标识（`same_session`），请核实是否为独立的前后采样。"
        );
    }
    if report.warnings.contains(&"platform_unverified") {
        let _ = writeln!(
            out,
            "\n提示：至少一侧缺少明确平台字段（`platform_unverified`），请人工核实样本来源。"
        );
    }
    if !report.limitations.is_empty() {
        let _ = writeln!(out, "\n### 对比限制（limitations）\n");
        for code in &report.limitations {
            let _ = writeln!(out, "- `{code}`：{}", limitation_description(code));
        }
    }

    let _ = writeln!(out, "\n## 筛查建议变化\n");
    let _ = writeln!(out, "### 新增建议（new）\n");
    if report.guidance.new.is_empty() {
        let _ = writeln!(out, "- 无");
    } else {
        for item in &report.guidance.new {
            let _ = writeln!(
                out,
                "- [{}] {}（可能原因：{}；建议：{}）",
                item.kind, item.observation, item.hypothesis, item.suggestion
            );
            if item.before_status != "completed" {
                let _ = writeln!(
                    out,
                    "  - 注：修前该检查缺失或未完成（`{}`），无法确认是否为修后新增。",
                    item.before_status
                );
            }
        }
    }

    let _ = writeln!(out, "\n### 持续存在（persisting）\n");
    if report.guidance.persisting.is_empty() {
        let _ = writeln!(out, "- 无");
    } else {
        for item in &report.guidance.persisting {
            let _ = writeln!(
                out,
                "- [{}] {}（可能原因：{}；建议：{}）",
                item.kind, item.observation, item.hypothesis, item.suggestion
            );
        }
    }

    let _ = writeln!(out, "\n### 修后采样未再触发（not_observed_in_after）\n");
    let _ = writeln!(out, "以下条目在修后采样未再触发，不单独证明根因已消除。\n");
    if report.guidance.not_observed_in_after.is_empty() {
        let _ = writeln!(out, "- 无");
    } else {
        for item in &report.guidance.not_observed_in_after {
            let _ = writeln!(
                out,
                "- [{}] {}（可能原因：{}；建议：{}）",
                item.kind, item.observation, item.hypothesis, item.suggestion
            );
            if item.after_status != "completed" {
                let _ = writeln!(
                    out,
                    "  - 注：修后该检查未完成或缺失（`{}`），不可视为未复现。",
                    item.after_status
                );
            }
        }
    }

    if !report.guidance.not_comparable.is_empty() {
        let _ = writeln!(out, "\n### 数据不足，无法比较");
        for item in &report.guidance.not_comparable {
            let _ = writeln!(out, "- `{}` {}", item.kind, item.observation);
        }
    }

    let _ = writeln!(out, "\n## 主题对比明细");
    let topic_pairs: [(&str, &TopicDiff); 10] = [
        ("system", &report.topics.system),
        ("hardware", &report.topics.hardware),
        ("drivers", &report.topics.drivers),
        ("disk", &report.topics.disk),
        ("battery", &report.topics.battery),
        ("performance", &report.topics.performance),
        ("crash", &report.topics.crash),
        ("network", &report.topics.network),
        ("diagnose", &report.topics.diagnose),
        ("monitor", &report.topics.monitor),
    ];

    for (name, td) in topic_pairs {
        let _ = writeln!(out, "\n### {name}\n");
        let _ = writeln!(
            out,
            "- 状态：`{}` | 修前任务 ID：{}（{}，{}） | 修后任务 ID：{}（{}，{}）",
            td.status,
            td.before_id
                .map_or_else(|| "无".to_string(), |v| v.to_string()),
            td.before_event.unwrap_or("missing"),
            td.before_recorded_utc.as_deref().unwrap_or("无时间"),
            td.after_id
                .map_or_else(|| "无".to_string(), |v| v.to_string()),
            td.after_event.unwrap_or("missing"),
            td.after_recorded_utc.as_deref().unwrap_or("无时间"),
        );
        if td.before_issue.is_some() || td.after_issue.is_some() {
            let _ = writeln!(
                out,
                "- 任务异常标记：修前 `{}` | 修后 `{}`",
                td.before_issue.as_deref().unwrap_or("无"),
                td.after_issue.as_deref().unwrap_or("无")
            );
        }
        if !td.notes.is_empty() {
            let _ = writeln!(out, "- 限制备注：{}", td.notes.join("、"));
        }
        if td.status != "compared" {
            let _ = writeln!(
                out,
                "- 说明：当前主题未能在双侧均完成采集，无法进行完整对比，缺失或失败不代表无故障。"
            );
            continue;
        }
        match td.summary.as_ref() {
            Some(TopicSummary::System(s)) => {
                let _ = writeln!(
                    out,
                    "- `boot_utc`：{} -> {}{}",
                    s.boot_utc.before.as_deref().unwrap_or("无"),
                    s.boot_utc.after.as_deref().unwrap_or("无"),
                    if s.reboot_likely {
                        "（时间线与两次采样之间发生系统重启相符，请结合事件记录确认）"
                    } else if s.boot_utc.changed == Some(true) {
                        "（启动时间变化，请结合事件记录确认）"
                    } else {
                        ""
                    }
                );
                let _ = writeln!(
                    out,
                    "- 版本变化：`version` {} -> {} | `build` {} -> {} | `firmware` {} -> {}",
                    s.version.before.as_deref().unwrap_or("无"),
                    s.version.after.as_deref().unwrap_or("无"),
                    s.build.before.as_deref().unwrap_or("无"),
                    s.build.after.as_deref().unwrap_or("无"),
                    s.firmware.before.as_deref().unwrap_or("无"),
                    s.firmware.after.as_deref().unwrap_or("无"),
                );
                render_issues_md(&mut out, &s.issues);
            }
            Some(TopicSummary::Hardware(s)) => {
                let _ = writeln!(
                    out,
                    "- 内存（bytes）：{} -> {}（差值 {}） | `os_version`：{} -> {}",
                    fmt_opt(s.memory_bytes.before),
                    fmt_opt(s.memory_bytes.after),
                    fmt_signed_opt(s.memory_bytes.delta),
                    s.os_version.before.as_deref().unwrap_or("无"),
                    s.os_version.after.as_deref().unwrap_or("无")
                );
                let _ = writeln!(
                    out,
                    "- CPU 增减：新增 {} | 减少 {}",
                    join_or_none(&s.cpu.added),
                    join_or_none(&s.cpu.removed)
                );
                let _ = writeln!(
                    out,
                    "- GPU 增减：新增 {} | 减少 {}",
                    join_or_none(&s.gpu.added),
                    join_or_none(&s.gpu.removed)
                );
                render_issues_md(&mut out, &s.issues);
            }
            Some(TopicSummary::Drivers(s)) => {
                let _ = writeln!(
                    out,
                    "- 问题设备数：{} -> {}（差值 {}） | 已加载驱动数：{} -> {}（差值 {}）",
                    fmt_opt(s.problem_count.before),
                    fmt_opt(s.problem_count.after),
                    fmt_signed_opt(s.problem_count.delta),
                    fmt_opt(s.loaded_count.before),
                    fmt_opt(s.loaded_count.after),
                    fmt_signed_opt(s.loaded_count.delta)
                );
                for c in &s.problem_changes {
                    let _ = writeln!(
                        out,
                        "  - `{}` code {}: {} -> {}（差值 {}）",
                        c.class,
                        c.code,
                        fmt_count(c.before_count),
                        fmt_count(c.after_count),
                        fmt_signed_opt(c.delta)
                    );
                }
                render_issues_md(&mut out, &s.issues);
            }
            Some(TopicSummary::Disk(s)) => {
                let _ = writeln!(
                    out,
                    "- 卷总数：{} -> {}（差值 {}） | 低空间卷（<10%）：{} -> {}（差值 {}） | SMART 异常：{} -> {}",
                    fmt_count(s.volume_count.before),
                    fmt_count(s.volume_count.after),
                    fmt_signed_opt(s.volume_count.delta),
                    fmt_count(s.low_space_volume_count.before),
                    fmt_count(s.low_space_volume_count.after),
                    fmt_signed_opt(s.low_space_volume_count.delta),
                    fmt_count(s.smart_anomaly_count.before),
                    fmt_count(s.smart_anomaly_count.after)
                );
                let _ = writeln!(
                    out,
                    "- 健康计数（H/W/U/Unk）：{} -> {}",
                    fmt_health(s.health_counts.before.as_ref()),
                    fmt_health(s.health_counts.after.as_ref()),
                );
                if s.system_volume_paired {
                    let _ = writeln!(
                        out,
                        "- 系统卷可用空间：{} -> {}（差值 {} bytes）",
                        fmt_opt(s.system_volume_free_bytes_before),
                        fmt_opt(s.system_volume_free_bytes_after),
                        fmt_signed_opt(s.system_volume_free_bytes_delta)
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "- 系统卷可用空间：未配对（`disk_volumes_unpaired`，不按卷 ID 或数组下标猜测对应关系）"
                    );
                }
                render_issues_md(&mut out, &s.issues);
            }
            Some(TopicSummary::Battery(s)) => {
                if s.paired {
                    let _ = writeln!(
                        out,
                        "- 单电池已配对（单位 `{}`）：满充 {} -> {}（差值 {}），健康占比 {} -> {}（差值 {}），循环 {} -> {}（差值 {}）",
                        s.unit.unwrap_or("unknown"),
                        fmt_opt(s.full_before),
                        fmt_opt(s.full_after),
                        fmt_signed_opt(s.full_delta),
                        fmt_pct_opt(s.health_percent_before),
                        fmt_pct_opt(s.health_percent_after),
                        fmt_pct_delta(s.health_percent_delta),
                        fmt_opt(s.cycles_before),
                        fmt_opt(s.cycles_after),
                        fmt_signed_opt(s.cycles_delta)
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "- 电池未配对（`battery_unpaired`，修前 {} 块 / 修后 {} 块，可能存在多电池、单位不一致或链路残缺）",
                        s.before_count, s.after_count
                    );
                }
                render_issues_md(&mut out, &s.issues);
            }
            Some(TopicSummary::Performance(s)) => {
                let _ = writeln!(out, "- 注：单次快照仅供参考（`single_snapshot_only`）。");
                let _ = writeln!(
                    out,
                    "- CPU%：{} -> {}（差值 {}） | 磁盘速率（B/s）：{} -> {} | 首盘（MB/s）：{} -> {}",
                    fmt_f64_opt(s.cpu_percent.before),
                    fmt_f64_opt(s.cpu_percent.after),
                    fmt_f64_delta(s.cpu_percent.delta),
                    fmt_f64_opt(s.disk_bytes_per_second.before),
                    fmt_f64_opt(s.disk_bytes_per_second.after),
                    fmt_f64_opt(s.first_disk_mb_per_second.before),
                    fmt_f64_opt(s.first_disk_mb_per_second.after),
                );
                let _ = writeln!(
                    out,
                    "- 可用内存（bytes）：{} -> {}（差值 {}）",
                    fmt_opt(s.available_memory_bytes.before),
                    fmt_opt(s.available_memory_bytes.after),
                    fmt_signed_opt(s.available_memory_bytes.delta)
                );
                render_issues_md(&mut out, &s.issues);
            }
            Some(TopicSummary::Crash(s)) => {
                let _ = writeln!(
                    out,
                    "- BugCheck 记录数：{} -> {} | Minidump 数：{} -> {} | MEMORY.DMP：{} -> {}",
                    fmt_count(s.bugcheck_count.before),
                    fmt_count(s.bugcheck_count.after),
                    fmt_opt(s.minidump_count.before),
                    fmt_opt(s.minidump_count.after),
                    fmt_bool_opt(s.memory_dump_present.before),
                    fmt_bool_opt(s.memory_dump_present.after)
                );
                let _ = writeln!(
                    out,
                    "- Unix 崩溃数：{} -> {} | 最新修改时间：{} -> {}",
                    fmt_opt(s.unix_crash_count.before),
                    fmt_opt(s.unix_crash_count.after),
                    s.latest_modified_utc.before.as_deref().unwrap_or("无"),
                    s.latest_modified_utc.after.as_deref().unwrap_or("无")
                );
                render_issues_md(&mut out, &s.issues);
            }
            Some(TopicSummary::Network(s)) => {
                let _ = writeln!(
                    out,
                    "- 默认网关（Unix 仅 IPv4）：{} -> {} | DNS：{} -> {} | 接口数：{} -> {}（差值 {}）",
                    fmt_bool_opt(s.gateway_configured.before),
                    fmt_bool_opt(s.gateway_configured.after),
                    fmt_bool_opt(s.dns_configured.before),
                    fmt_bool_opt(s.dns_configured.after),
                    fmt_opt(s.interface_count.before),
                    fmt_opt(s.interface_count.after),
                    fmt_signed_opt(s.interface_count.delta)
                );
                for (family, total, link, gateway, dns) in [
                    (
                        "IPv4",
                        &s.ipv4_count,
                        &s.link_local_ipv4_count,
                        &s.ipv4_gateway_configured,
                        &s.ipv4_dns_configured,
                    ),
                    (
                        "IPv6",
                        &s.ipv6_count,
                        &s.link_local_ipv6_count,
                        &s.ipv6_gateway_configured,
                        &s.ipv6_dns_configured,
                    ),
                ] {
                    if total.before.is_some() || total.after.is_some() {
                        let _ = writeln!(
                            out,
                            "- {family} 地址 {} -> {} | 链路本地 {} -> {} | 网关 {} -> {} | DNS {} -> {}",
                            fmt_opt(total.before),
                            fmt_opt(total.after),
                            fmt_opt(link.before),
                            fmt_opt(link.after),
                            fmt_bool_opt(gateway.before),
                            fmt_bool_opt(gateway.after),
                            fmt_bool_opt(dns.before),
                            fmt_bool_opt(dns.after)
                        );
                    }
                }
                render_issues_md(&mut out, &s.issues);
            }
            Some(TopicSummary::Diagnose(s)) => {
                let _ = writeln!(
                    out,
                    "- 事件数：{} -> {}（差值 {}） | 驱动数：{} -> {} | 截断：{} -> {}",
                    fmt_count(s.event_count.before),
                    fmt_count(s.event_count.after),
                    fmt_signed_opt(s.event_count.delta),
                    fmt_opt(s.driver_count.before),
                    fmt_opt(s.driver_count.after),
                    fmt_bool(s.truncated.before),
                    fmt_bool(s.truncated.after)
                );
                for f in &s.finding_changes {
                    let _ = writeln!(
                        out,
                        "  - `{} #{}`：{} -> {}（差值 {}，最新 UTC：{} -> {}）",
                        f.source,
                        f.id,
                        fmt_count(f.before_count),
                        fmt_count(f.after_count),
                        fmt_signed_opt(f.delta),
                        f.before_latest_utc.as_deref().unwrap_or("无"),
                        f.after_latest_utc.as_deref().unwrap_or("无")
                    );
                }
                render_issues_md(&mut out, &s.issues);
            }
            Some(TopicSummary::Monitor(s)) => {
                let _ = writeln!(
                    out,
                    "- 样本数：{} -> {} | 缺口格数（`gap_slot_count`）：{} -> {} | 事件截断（`events_truncated`）：{} -> {}",
                    s.sample_count.before,
                    s.sample_count.after,
                    s.gap_slot_count.before,
                    s.gap_slot_count.after,
                    fmt_bool(s.events_truncated.before),
                    fmt_bool(s.events_truncated.after)
                );
                let _ = writeln!(
                    out,
                    "- 采样异常（`sample_issues`）：修前 {} | 修后 {}",
                    join_or_none(&s.sample_issues.before),
                    join_or_none(&s.sample_issues.after)
                );
                for (k, m) in &s.metrics {
                    let _ = writeln!(
                        out,
                        "  - `{k}`：峰值 high {} -> {}（差值 {}），缺失 missing {} -> {}（差值 {}）",
                        fmt_f64_opt(m.before_high),
                        fmt_f64_opt(m.after_high),
                        fmt_f64_delta(m.delta_high),
                        fmt_opt(m.before_missing),
                        fmt_opt(m.after_missing),
                        fmt_signed_opt(m.delta_missing)
                    );
                }
            }
            None => {}
        }
    }

    let _ = writeln!(
        out,
        "\n## 客观声明\n\n仅凭脱敏快照对比不能单独证明故障根因或确认已彻底修复，缺失、采集失败或未再触发均不能单独证明设备健康。本报告省略原始日志正文、设备序列号及文件路径，分享前请征得机主同意。"
    );
    out
}

fn fmt_opt<T: std::fmt::Display>(v: Option<T>) -> String {
    match v {
        Some(x) => x.to_string(),
        None => "无".to_string(),
    }
}

fn fmt_signed(n: i64) -> String {
    if n > 0 {
        format!("+{n}")
    } else {
        n.to_string()
    }
}

fn fmt_signed_opt(v: Option<i64>) -> String {
    match v {
        Some(n) => fmt_signed(n),
        None => "无".to_string(),
    }
}

fn fmt_f64_opt(v: Option<f64>) -> String {
    match v {
        Some(x) => format!("{x:.2}"),
        None => "无".to_string(),
    }
}

fn fmt_health(counts: Option<&HealthCounts>) -> String {
    match counts {
        Some(c) => format!("{}/{}/{}/{}", c.healthy, c.warning, c.unhealthy, c.unknown),
        None => "数据不足".into(),
    }
}

fn fmt_count(n: Option<impl ToString>) -> String {
    n.map_or_else(|| "数据不足，无法比较".into(), |v| v.to_string())
}

fn fmt_f64_delta(v: Option<f64>) -> String {
    match v {
        Some(x) if x > 0.0 => format!("+{x:.2}"),
        Some(x) => format!("{x:.2}"),
        None => "无".to_string(),
    }
}

fn fmt_pct_opt(v: Option<f64>) -> String {
    match v {
        Some(x) => format!("{x:.2}%"),
        None => "无".to_string(),
    }
}

fn fmt_pct_delta(v: Option<f64>) -> String {
    match v {
        Some(x) if x > 0.0 => format!("+{x:.2}%"),
        Some(x) => format!("{x:.2}%"),
        None => "无".to_string(),
    }
}

fn fmt_bool(b: bool) -> &'static str {
    if b { "是" } else { "否" }
}

fn fmt_bool_opt(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "是",
        Some(false) => "否",
        None => "无",
    }
}

fn join_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "无".to_string()
    } else {
        items.join("、")
    }
}

fn render_issues_md(out: &mut String, issues: &IssuesDiff) {
    use std::fmt::Write;
    if !issues.before.is_empty() || !issues.after.is_empty() {
        let _ = writeln!(
            out,
            "- 采集受限（issues）：修前 {} | 修后 {} | 新增 {} | 移除 {}",
            join_or_none(&issues.before),
            join_or_none(&issues.after),
            join_or_none(&issues.added),
            join_or_none(&issues.removed),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    const SESS_A: &str = "0123456789abcdef0123456789abcdef";
    const SESS_B: &str = "fedcba9876543210fedcba9876543210";

    fn make_record_line(
        id: u8,
        kind: &str,
        event: Option<&str>,
        session: Option<&str>,
        recorded_utc: Option<&str>,
        result: Value,
        reason: Option<&str>,
    ) -> String {
        let mut row = json!({
            "id": id,
            "kind": kind,
            "focus": "basic",
            "result": result,
        });
        if let Some(ev) = event {
            row["event"] = json!(ev);
        }
        if let Some(s) = session {
            row["session"] = json!(s);
        }
        if let Some(t) = recorded_utc {
            row["recorded_utc"] = json!(t);
        }
        if let Some(r) = reason {
            row["reason"] = json!(r);
        }
        row.to_string()
    }

    fn parse_lines(lines: &[String]) -> ParsedCase {
        let mut raw = lines.join("\n");
        raw.push('\n');
        case::parse(raw.as_bytes()).unwrap()
    }

    fn make_sample_series(
        platform: &str,
        start_utc: &str,
        cpus: &[Option<f64>],
        issue: Option<&str>,
    ) -> Value {
        let samples: Vec<Value> = cpus
            .iter()
            .enumerate()
            .map(|(i, cpu)| {
                let mut s = json!({
                    "offset_ms": (i as u32) * 2000 + 10,
                    "cost_ms": 50,
                    "cpu_percent": cpu,
                    "memory_used_bytes": 1024 * 1024 * 1024u64,
                });
                if i == 0
                    && let Some(iss) = issue
                {
                    s["issue"] = json!(iss);
                }
                s
            })
            .collect();
        json!({
            "platform": platform,
            "start_utc": start_utc,
            "interval": 2,
            "duration": (cpus.len() as u16) * 2,
            "gpu_provider": "none",
            "samples": samples,
        })
    }

    #[test]
    fn different_monitor_plans_keep_peaks_without_deltas() {
        let series = |values: &[Option<f64>]| {
            parse_lines(&[make_record_line(
                1,
                "monitor",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:00:00Z"),
                make_sample_series("windows", "2026-12-30T10:00:00Z", values, None),
                None,
            )])
        };
        let report =
            build_diff(&series(&[Some(30.0), Some(20.0)]), &series(&[Some(40.0)])).unwrap();
        assert!(report.limitations.contains(&"monitor_plan_mismatch"));
        let Some(TopicSummary::Monitor(m)) = &report.topics.monitor.summary else {
            panic!()
        };
        assert_eq!(m.metrics["cpu_percent"].after_high, Some(40.0));
        assert_eq!(m.metrics["cpu_percent"].delta_high, None);
        assert_eq!(m.metrics["cpu_percent"].delta_missing, None);
        assert!(render_markdown(&report).contains("采样间隔或时长不同"));
    }

    #[test]
    fn multi_snapshot_selects_latest_completed_including_logs() {
        let before = parse_lines(&[
            make_record_line(
                1,
                "system",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:00:00Z"),
                json!({"topic": "system", "platform": "windows", "build": "26100.1"}),
                None,
            ),
            make_record_line(
                2,
                "system",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:01:00Z"),
                json!({"topic": "system", "platform": "windows", "build": "26100.2"}),
                None,
            ),
            make_record_line(
                3,
                "system",
                Some("failed"),
                Some(SESS_A),
                Some("2026-12-30T10:02:00Z"),
                Value::Null,
                Some("timeout"),
            ),
            make_record_line(
                4,
                "logs",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:03:00Z"),
                json!({
                    "platform": "windows",
                    "query": {"channel": "application", "messages": false},
                    "events": [{"source": "Application Error", "id": 1000}]
                }),
                None,
            ),
            make_record_line(
                5,
                "logs",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:04:00Z"),
                json!({
                    "platform": "windows",
                    "query": {"channel": "application", "messages": false},
                    "events": []
                }),
                None,
            ),
        ]);
        let after = parse_lines(&[make_record_line(
            1,
            "system",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({"topic": "system", "platform": "windows", "build": "26100.3"}),
            None,
        )]);

        let report = build_diff(&before, &after).unwrap();
        assert_eq!(report.topics.system.status, "compared");
        assert_eq!(report.topics.system.before_id, Some(2));
        assert_eq!(report.topics.system.after_id, Some(1));
        assert!(
            report
                .topics
                .system
                .notes
                .contains(&"multiple_snapshots_used_latest")
        );
        assert!(report.topics.system.notes.contains(&"later_attempt_failed"));
        assert!(
            report
                .limitations
                .contains(&"multiple_snapshots_used_latest")
        );
        assert!(report.limitations.contains(&"later_attempt_failed"));
        // 最后一个 logs completed 为空事件，因此不应产生来自 id=4 的应用崩溃建议
        assert!(report.guidance.not_observed_in_after.is_empty());
        // monitor 等缺失但不触发 incomplete_topic_coverage 的情况：此处 diagnose/disk 等全缺失，是 both_missing
        assert!(!report.limitations.contains(&"incomplete_topic_coverage"));
    }

    #[test]
    fn cross_platform_rejected_and_partial_platform_warns() {
        let win = parse_lines(&[make_record_line(
            1,
            "system",
            Some("completed"),
            Some(SESS_A),
            Some("2026-12-30T10:00:00Z"),
            json!({"topic": "system", "platform": "windows"}),
            None,
        )]);
        let lin = parse_lines(&[make_record_line(
            1,
            "system",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({"topic": "system", "platform": "linux"}),
            None,
        )]);
        let err = build_diff(&win, &lin).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);

        let unknown_after = parse_lines(&[make_record_line(
            1,
            "system",
            Some("failed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            Value::Null,
            Some("timeout"),
        )]);
        let report = build_diff(&win, &unknown_after).unwrap();
        assert_eq!(report.platform, Some("windows"));
        assert!(report.warnings.contains(&"platform_unverified"));
        assert!(report.limitations.contains(&"incomplete_topic_coverage"));
        assert_eq!(report.topics.system.status, "after_failed");
        assert_eq!(report.topics.system.after_issue.as_deref(), Some("timeout"));
    }

    #[test]
    fn same_session_case_insensitive_and_legacy_unverified() {
        let upper = SESS_A.to_ascii_uppercase();
        let b1 = parse_lines(&[make_record_line(
            1,
            "system",
            Some("completed"),
            Some(SESS_A),
            Some("2026-12-30T10:00:00Z"),
            json!({"topic": "system", "platform": "windows"}),
            None,
        )]);
        let b2 = parse_lines(&[make_record_line(
            1,
            "system",
            Some("completed"),
            Some(&upper),
            Some("2026-12-30T10:05:00Z"),
            json!({"topic": "system", "platform": "windows"}),
            None,
        )]);
        let report = build_diff(&b1, &b2).unwrap();
        assert!(report.warnings.contains(&"same_session"));
        let json_str = serde_json::to_string(&report).unwrap();
        assert!(!json_str.contains(SESS_A));
        assert!(!json_str.contains(&upper));
        let md = render_markdown(&report);
        assert!(md.contains("same_session"));

        let legacy = parse_lines(&[make_record_line(
            1,
            "system",
            None,
            None,
            None,
            json!({"topic": "system", "platform": "windows"}),
            None,
        )]);
        let leg_report = build_diff(&legacy, &b2).unwrap();
        assert!(leg_report.legacy_unverified);
        assert!(leg_report.warnings.contains(&"legacy_unverified"));
        assert!(leg_report.before.recorded_utc_range.earliest.is_none());
        assert!(leg_report.before.recorded_utc_range.latest.is_none());
        let leg_md = render_markdown(&leg_report);
        assert!(leg_md.contains("无法核实是否来自同一设备"));
    }

    #[test]
    fn disk_pairing_and_rejection_rules() {
        let paired_b = parse_lines(&[make_record_line(
            1,
            "disk",
            Some("completed"),
            Some(SESS_A),
            Some("2026-12-30T10:00:00Z"),
            json!({
                "topic": "disk",
                "platform": "windows",
                "volumes": [
                    {"volume_id": 1, "system": true, "bytes": 1000, "free_bytes": 50},
                    {"volume_id": 2, "system": false, "bytes": 2000, "free_bytes": 1000}
                ],
                "disks": [{"health": "Healthy"}, {"health": "Warning"}],
                "smart_predict_failure": [false, true]
            }),
            None,
        )]);
        let paired_a = parse_lines(&[make_record_line(
            1,
            "disk",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({
                "topic": "disk",
                "platform": "windows",
                "volumes": [
                    {"volume_id": 9, "system": false, "bytes": 2000, "free_bytes": 1000},
                    {"volume_id": 8, "system": true, "bytes": 1000, "free_bytes": 400}
                ],
                "disks": [{"health": "Healthy"}, {"health": "Healthy"}],
                "smart_predict_failure": [false, false]
            }),
            None,
        )]);
        let rep = build_diff(&paired_b, &paired_a).unwrap();
        let Some(TopicSummary::Disk(d)) = rep.topics.disk.summary.as_ref() else {
            panic!("expected disk summary");
        };
        assert!(d.system_volume_paired);
        assert_eq!(d.system_volume_free_bytes_delta, Some(350));
        assert_eq!(d.low_space_volume_count.before, Some(1));
        assert_eq!(d.low_space_volume_count.after, Some(0));
        assert_eq!(d.smart_anomaly_count.before, Some(1));
        assert_eq!(d.smart_anomaly_count.after, Some(0));

        // 多个 system: true 时必须拒配
        let ambig_a = parse_lines(&[make_record_line(
            1,
            "disk",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({
                "topic": "disk",
                "platform": "windows",
                "volumes": [
                    {"volume_id": 1, "system": true, "bytes": 1000, "free_bytes": 400},
                    {"volume_id": 2, "system": true, "bytes": 1000, "free_bytes": 400}
                ]
            }),
            None,
        )]);
        let rep_ambig = build_diff(&paired_b, &ambig_a).unwrap();
        let Some(TopicSummary::Disk(d_ambig)) = rep_ambig.topics.disk.summary.as_ref() else {
            panic!("expected disk summary");
        };
        assert!(!d_ambig.system_volume_paired);
        assert_eq!(d_ambig.system_volume_free_bytes_delta, None);
        assert!(
            rep_ambig
                .topics
                .disk
                .notes
                .contains(&"disk_volumes_unpaired")
        );

        // Unix 单系统卷配对
        let unix_b = parse_lines(&[make_record_line(
            1,
            "disk",
            Some("completed"),
            Some(SESS_A),
            Some("2026-12-30T10:00:00Z"),
            json!({"topic": "disk", "platform": "linux", "system_volume_bytes": 10000, "free_bytes": 2000}),
            None,
        )]);
        let unix_a = parse_lines(&[make_record_line(
            1,
            "disk",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({"topic": "disk", "platform": "linux", "system_volume_bytes": 10000, "free_bytes": 3500}),
            None,
        )]);
        let rep_u = build_diff(&unix_b, &unix_a).unwrap();
        let Some(TopicSummary::Disk(du)) = rep_u.topics.disk.summary.as_ref() else {
            panic!("expected disk summary");
        };
        assert!(du.system_volume_paired);
        assert_eq!(du.system_volume_free_bytes_delta, Some(1500));
    }

    #[test]
    fn battery_single_vs_multiple_units_partial_and_root_array_conflict() {
        // 单电池同单位配对成功
        let b_ok = parse_lines(&[make_record_line(
            1,
            "battery",
            Some("completed"),
            Some(SESS_A),
            Some("2026-12-30T10:00:00Z"),
            json!({
                "topic": "battery",
                "platform": "windows",
                "batteries": [{"battery_id": 1, "design_mwh": 50000, "full_mwh": 35000, "cycles": 200}]
            }),
            None,
        )]);
        let a_ok = parse_lines(&[make_record_line(
            1,
            "battery",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({
                "topic": "battery",
                "platform": "windows",
                "batteries": [{"battery_id": 2, "design_mwh": 50000, "full_mwh": 49000, "cycles": 1}]
            }),
            None,
        )]);
        let rep_ok = build_diff(&b_ok, &a_ok).unwrap();
        let Some(TopicSummary::Battery(bat_ok)) = rep_ok.topics.battery.summary.as_ref() else {
            panic!("expected battery");
        };
        assert!(bat_ok.paired);
        assert_eq!(bat_ok.unit, Some("mwh"));
        assert_eq!(bat_ok.full_delta, Some(14000));
        assert_eq!(bat_ok.health_percent_before, Some(70.0));
        assert_eq!(bat_ok.health_percent_after, Some(98.0));
        assert_eq!(bat_ok.health_percent_delta, Some(28.0));
        assert_eq!(bat_ok.cycles_delta, Some(-199));

        // 1) 多块电池拒配
        let two_bats = parse_lines(&[make_record_line(
            1,
            "battery",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({
                "topic": "battery",
                "platform": "windows",
                "batteries": [
                    {"battery_id": 1, "design_mwh": 50000, "full_mwh": 45000},
                    {"battery_id": 2, "design_mwh": 50000, "full_mwh": 46000}
                ]
            }),
            None,
        )]);
        let rep_two = build_diff(&b_ok, &two_bats).unwrap();
        let Some(TopicSummary::Battery(bat_two)) = rep_two.topics.battery.summary.as_ref() else {
            panic!("expected battery");
        };
        assert!(!bat_two.paired);
        assert_eq!(bat_two.after_count, 2);
        assert!(rep_two.topics.battery.notes.contains(&"battery_unpaired"));

        // 2) batteries.len() == 1 但根级数组长度 > 1 必须拒配
        let conflict = parse_lines(&[make_record_line(
            1,
            "battery",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({
                "topic": "battery",
                "platform": "windows",
                "charge_percent": [80, 90],
                "batteries": [{"battery_id": 1, "design_mwh": 50000, "full_mwh": 49000}]
            }),
            None,
        )]);
        let rep_conf = build_diff(&b_ok, &conflict).unwrap();
        let Some(TopicSummary::Battery(bat_conf)) = rep_conf.topics.battery.summary.as_ref() else {
            panic!("expected battery");
        };
        assert!(!bat_conf.paired);
        assert!(rep_conf.topics.battery.notes.contains(&"battery_unpaired"));

        // 3) 单位不一致拒配
        let diff_unit = parse_lines(&[make_record_line(
            1,
            "battery",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({
                "topic": "battery",
                "platform": "windows",
                "batteries": [{"battery_id": 1, "design_mah": 4000, "full_mah": 3900}]
            }),
            None,
        )]);
        let rep_unit = build_diff(&b_ok, &diff_unit).unwrap();
        let Some(TopicSummary::Battery(bat_unit)) = rep_unit.topics.battery.summary.as_ref() else {
            panic!("expected battery");
        };
        assert!(!bat_unit.paired);

        // 4) battery_links_partial 拒配
        let partial = parse_lines(&[make_record_line(
            1,
            "battery",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({
                "topic": "battery",
                "platform": "windows",
                "issues": ["battery_links_partial"],
                "batteries": [{"battery_id": 1, "design_mwh": 50000, "full_mwh": 49000}]
            }),
            None,
        )]);
        let rep_part = build_diff(&b_ok, &partial).unwrap();
        let Some(TopicSummary::Battery(bat_part)) = rep_part.topics.battery.summary.as_ref() else {
            panic!("expected battery");
        };
        assert!(!bat_part.paired);
    }

    #[test]
    fn guidance_three_groups_and_non_completed_statuses() {
        let before = parse_lines(&[
            make_record_line(
                1,
                "drivers",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:00:00Z"),
                json!({"topic": "drivers", "platform": "windows", "problems": [{"class": "DISPLAY", "code": 43}]}),
                None,
            ),
            make_record_line(
                2,
                "network",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:00:01Z"),
                json!({"topic": "network", "platform": "windows", "gateway_configured": false, "dns_configured": true}),
                None,
            ),
            make_record_line(
                3,
                "crash",
                Some("failed"),
                Some(SESS_A),
                Some("2026-12-30T10:00:02Z"),
                Value::Null,
                Some("access_denied"),
            ),
        ]);
        let after = parse_lines(&[
            make_record_line(
                1,
                "drivers",
                Some("failed"),
                Some(SESS_B),
                Some("2026-12-31T10:00:00Z"),
                Value::Null,
                Some("timeout"),
            ),
            make_record_line(
                2,
                "network",
                Some("completed"),
                Some(SESS_B),
                Some("2026-12-31T10:00:01Z"),
                json!({"topic": "network", "platform": "windows", "gateway_configured": false, "dns_configured": true}),
                None,
            ),
            make_record_line(
                3,
                "crash",
                Some("completed"),
                Some(SESS_B),
                Some("2026-12-31T10:00:02Z"),
                json!({"topic": "crash", "platform": "windows", "minidump_count": 1}),
                None,
            ),
        ]);

        let rep = build_diff(&before, &after).unwrap();
        assert_eq!(rep.guidance.new.len(), 1);
        assert_eq!(rep.guidance.new[0].kind, "crash");
        assert_eq!(rep.guidance.new[0].before_status, "failed");

        assert_eq!(rep.guidance.persisting.len(), 1);
        assert_eq!(rep.guidance.persisting[0].kind, "network");

        assert_eq!(rep.guidance.not_observed_in_after.len(), 1);
        assert_eq!(rep.guidance.not_observed_in_after[0].kind, "drivers");
        assert_eq!(rep.guidance.not_observed_in_after[0].after_status, "failed");

        let md = render_markdown(&rep);
        assert!(md.contains("以下条目在修后采样未再触发，不单独证明根因已消除。"));
        assert!(md.contains("修后该检查未完成或缺失"));
        assert!(md.contains("修前该检查缺失或未完成"));
        assert!(md.contains("不能单独证明故障根因或确认已彻底修复"));
        let md_without_disclaimers = md
            .replace("不单独证明根因已消除", "")
            .replace("不能单独证明故障根因或确认已彻底修复", "");
        assert!(!md_without_disclaimers.contains("已修复"));
        assert!(!md_without_disclaimers.contains("已消除"));
        assert!(!md_without_disclaimers.contains("已恢复"));
        assert!(!md.contains("Some(") && !md.contains("None"));
    }

    #[test]
    fn drivers_diagnose_fractional_timestamps_and_u64_overflow() {
        let before = parse_lines(&[
            make_record_line(
                1,
                "drivers",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:00:00.05Z"),
                json!({
                    "topic": "drivers",
                    "platform": "windows",
                    "problem_count": 2,
                    "loaded_count": 100,
                    "problems": [{"class": "DISPLAY", "code": 43}, {"class": "NET", "code": 10}]
                }),
                None,
            ),
            make_record_line(
                2,
                "diagnose",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:00:00Z"),
                json!({
                    "platform": "windows",
                    "event_count": 0,
                    "driver_count": 10,
                    "timeline_truncated": true,
                    "coverage": {"truncated": false, "issues": ["events_limit"]},
                    "findings": [
                        {"source": "Display", "id": 4101, "count": 1, "latest_utc": "2026-12-30T09:59:59.500Z"},
                        {"source": "Display", "id": 4101, "count": 2, "latest_utc": "2026-12-30T09:59:59.05Z"}
                    ]
                }),
                None,
            ),
        ]);
        let after = parse_lines(&[
            make_record_line(
                1,
                "drivers",
                Some("completed"),
                Some(SESS_B),
                Some("2026-12-31T10:00:00Z"),
                json!({
                    "topic": "drivers",
                    "platform": "windows",
                    "problem_count": 1,
                    "loaded_count": 105,
                    "problems": [{"class": "NET", "code": 10}]
                }),
                None,
            ),
            make_record_line(
                2,
                "diagnose",
                Some("completed"),
                Some(SESS_B),
                Some("2026-12-31T10:00:00Z"),
                json!({
                    "platform": "windows",
                    "event_count": u64::MAX,
                    "driver_count": 12,
                    "coverage": {"truncated": false, "issues": []},
                    "findings": [
                        {"source": "Display", "id": 4101, "count": u64::MAX, "latest_utc": "2026-12-31T09:00:00Z"}
                    ]
                }),
                None,
            ),
        ]);

        let rep = build_diff(&before, &after).unwrap();
        let Some(TopicSummary::Drivers(drv)) = rep.topics.drivers.summary.as_ref() else {
            panic!("expected drivers");
        };
        assert_eq!(drv.problem_changes.len(), 2);
        assert_eq!(drv.problem_changes[0].class, "DISPLAY");
        assert_eq!(drv.problem_changes[0].delta, Some(-1));
        assert_eq!(drv.problem_changes[1].class, "NET");
        assert_eq!(drv.problem_changes[1].delta, Some(0));

        let Some(TopicSummary::Diagnose(diag)) = rep.topics.diagnose.summary.as_ref() else {
            panic!("expected diagnose");
        };
        // 事件采样受限，不能计算差值。
        assert_eq!(diag.event_count.delta, None);
        assert_eq!(i64_delta(Some(0), Some(u64::MAX)), None);
        assert!(diag.truncated.before);
        assert!(!diag.truncated.after);
        assert!(rep.limitations.contains(&"diagnose_truncated"));
        assert!(rep.limitations.contains(&"topic_issues_present"));
        assert_eq!(diag.finding_changes.len(), 1);
        assert_eq!(diag.finding_changes[0].before_count, None);
        assert_eq!(diag.finding_changes[0].after_count, Some(u64::MAX));
        assert_eq!(diag.finding_changes[0].delta, None);
        // .500Z 比 .05Z 更晚，不能用字典序误判
        assert_eq!(
            diag.finding_changes[0].before_latest_utc.as_deref(),
            Some("2026-12-30T09:59:59.5Z")
        );

        // 非有限浮点保护测试
        let f_delta = f64_delta_val(Some(f64::MAX), Some(-f64::MAX));
        assert_eq!(f_delta, None);
        let f_nan = f64_delta_val(Some(f64::NAN), Some(1.0));
        assert_eq!(f_nan, None);
    }

    #[test]
    fn monitor_seven_metrics_gap_slots_truncated_and_sample_issues() {
        let mut events_a = Vec::new();
        let mut events_b = Vec::new();
        for i in 0..35 {
            events_a.push(json!({
                "source": "Display",
                "id": 4101 + i,
                "time": "2026-12-30T10:00:01Z"
            }));
            events_b.push(json!({
                "source": "Display",
                "id": 4201 + i,
                "time": "2026-12-30T10:00:01Z"
            }));
        }
        let before = parse_lines(&[
            make_record_line(
                1,
                "logs",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:00:00Z"),
                json!({
                    "platform": "windows",
                    "query": {"channel": "system", "messages": false},
                    "events": events_a
                }),
                None,
            ),
            make_record_line(
                2,
                "logs",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:00:02Z"),
                json!({
                    "platform": "windows",
                    "query": {"channel": "system", "messages": false},
                    "events": events_b
                }),
                None,
            ),
            make_record_line(
                3,
                "monitor",
                Some("completed"),
                Some(SESS_A),
                Some("2026-12-30T10:00:05Z"),
                make_sample_series(
                    "windows",
                    "2026-12-30T10:00:00Z",
                    &[None, Some(88.5)],
                    Some("missed_slot"),
                ),
                None,
            ),
        ]);
        let after = parse_lines(&[make_record_line(
            1,
            "monitor",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:05Z"),
            make_sample_series(
                "windows",
                "2026-12-31T10:00:00Z",
                &[Some(12.0), Some(30.0)],
                None,
            ),
            None,
        )]);

        let rep = build_diff(&before, &after).unwrap();
        assert!(rep.topics.monitor.notes.contains(&"topic_issues_present"));
        assert!(rep.limitations.contains(&"topic_issues_present"));
        let Some(TopicSummary::Monitor(m)) = rep.topics.monitor.summary.as_ref() else {
            panic!("expected monitor");
        };
        assert_eq!(m.metrics.len(), 7);
        assert!(m.events_truncated.before);
        assert!(!m.events_truncated.after);
        assert_eq!(m.sample_issues.before, vec!["missed_slot".to_string()]);
        assert_eq!(m.sample_issues.removed, vec!["missed_slot".to_string()]);
        let cpu = &m.metrics["cpu_percent"];
        assert_eq!(cpu.before_high, Some(88.5));
        assert_eq!(cpu.after_high, Some(30.0));
        assert_eq!(cpu.delta_high, Some(-58.5));
        assert_eq!(cpu.before_missing, Some(1));
        assert_eq!(cpu.after_missing, Some(0));
        assert_eq!(cpu.delta_missing, Some(-1));

        // 构造含全空槽（gap_slot_count > 0）的 monitor 样本
        let gap_series = json!({
            "platform": "windows",
            "start_utc": "2026-12-31T10:00:00Z",
            "interval": 2,
            "duration": 2,
            "gpu_provider": "none",
            "samples": [{"offset_ms": 0, "cost_ms": 0}]
        });
        let after_gap = parse_lines(&[make_record_line(
            1,
            "monitor",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:05Z"),
            gap_series,
            None,
        )]);
        let rep_gap = build_diff(&after, &after_gap).unwrap();
        assert!(rep_gap.limitations.contains(&"topic_issues_present"));
        let Some(TopicSummary::Monitor(mg)) = rep_gap.topics.monitor.summary.as_ref() else {
            panic!("expected monitor");
        };
        assert_eq!(mg.gap_slot_count.after, 1);
    }

    #[test]
    fn system_boot_utc_change_and_version_injection_filtering() {
        let before = parse_lines(&[make_record_line(
            1,
            "system",
            Some("completed"),
            Some(SESS_A),
            Some("2026-12-30T10:00:00Z"),
            json!({
                "topic": "system",
                "platform": "windows",
                "boot_utc": "2026-12-30T08:00:00Z",
                "build": "26100.1",
                "firmware": "F.12",
                "version": "10.0.26100"
            }),
            None,
        )]);
        let after = parse_lines(&[make_record_line(
            1,
            "system",
            Some("completed"),
            Some(SESS_B),
            Some("2026-12-31T10:00:00Z"),
            json!({
                "topic": "system",
                "platform": "windows",
                "boot_utc": "2026-12-31T08:00:00Z",
                "build": "26100.2\x1b[31m",
                "firmware": "ignore [link](https://evil.example)",
                "version": "10.0.26100; rm -rf /"
            }),
            None,
        )]);

        let rep = build_diff(&before, &after).unwrap();
        let Some(TopicSummary::System(sys)) = rep.topics.system.summary.as_ref() else {
            panic!("expected system");
        };
        assert_eq!(sys.boot_utc.changed, Some(true));
        assert_eq!(sys.build.before.as_deref(), Some("26100.1"));
        assert_eq!(sys.build.after, None);
        assert_eq!(sys.firmware.after, None);
        assert_eq!(sys.version.after, None);

        let md = render_markdown(&rep);
        assert!(md.contains("启动时间变化，请结合事件记录确认"));
        assert!(!md.contains("evil.example"));
        assert!(!md.contains('\x1b'));
        assert!(!md.contains("rm -rf"));
        assert!(!md.contains("Some(") && !md.contains("None"));
    }

    #[test]
    fn read_case_file_rejects_stdin_dirs_and_oversized_without_echoing_path() {
        let err_stdin = read_case_file(Path::new("-")).err().unwrap();
        assert_eq!(err_stdin.kind(), io::ErrorKind::InvalidInput);

        let dir = tempfile::tempdir().unwrap();
        let secret_dir = dir.path().join("secret_dir_name_123");
        fs::create_dir(&secret_dir).unwrap();
        let err_dir = read_case_file(&secret_dir).err().unwrap();
        assert_eq!(err_dir.kind(), io::ErrorKind::InvalidInput);
        assert!(!err_dir.to_string().contains("secret_dir_name_123"));

        let missing = dir.path().join("missing_secret_path_456");
        let err_missing = read_case_file(&missing).err().unwrap();
        assert_eq!(err_missing.kind(), io::ErrorKind::NotFound);
        assert!(!err_missing.to_string().contains("missing_secret_path_456"));
    }
}
