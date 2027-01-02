//! Build both safe outputs from typed values. Never interpolate log text into either.
mod case;
mod diff;
pub mod incident;
pub mod offline;
mod timeline;
use super::{Event, Report, hardware::Hardware};
pub(crate) use case::reason as safe_reason;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::Path,
};
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

pub(crate) fn safe_result(data: &serde_json::Value) -> std::io::Result<serde_json::Value> {
    if crate::attended::export::sensitive(data) {
        return Err(invalid());
    }
    case::facts(data, 0)
}

pub(crate) fn managed_result(
    kind: &str,
    data: &serde_json::Value,
) -> io::Result<serde_json::Value> {
    use serde_json::json;
    let mut safe = safe_result(data)?;
    if matches!(
        data["platform"].as_str(),
        Some("Windows" | "windows" | "macOS" | "macos" | "Linux" | "linux")
    ) {
        safe["platform"] = data["platform"].clone();
    }
    match kind {
        "logs" if data["query"]["messages"] == false && data["events"].is_array() => {
            safe["query"]["messages"] = json!(false)
        }
        "diagnose" if data["findings"].is_array() && data.get("events").is_none() => {
            if let Some(rows) = data["timeline"].as_array() {
                let mut markers = Vec::new();
                for r in rows.iter().take(64) {
                    if let (Some(utc_time), Some(id)) = (r["utc"].as_str(), r["id"].as_u64()) {
                        let source = case::facts(&json!({"source":r["source"]}), 0)?;
                        markers.push(json!({
                            "utc":utc(timestamp(utc_time)?)?, "id":id, "source":source["source"]
                        }));
                    }
                }
                safe["timeline"] = markers.into();
            }
        }
        "logs" | "diagnose" => return Err(invalid()),
        _ if data["topic"] == kind => safe["topic"] = json!(kind),
        _ => return Err(invalid()),
    }
    Ok(safe)
}

pub(crate) fn managed_summary(
    first: &[u8],
    second: Option<&[u8]>,
) -> io::Result<serde_json::Value> {
    let parsed = case::parse(first)?;
    match second {
        Some(other) => diff::summary(&parsed, &case::parse(other)?),
        None => Ok(case::summary(&parsed)),
    }
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Format {
    Summary,
    Markdown,
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid MendLAN diagnostic report",
    )
}

pub fn diff(before: &Path, after: &Path, format: Format) -> io::Result<()> {
    diff::run(before, after, format)
}

pub fn convert(path: &Path, format: Format) -> io::Result<()> {
    const MAX: usize = 8 * 1024 * 1024;
    let input: Box<dyn Read> = if path == Path::new("-") {
        Box::new(io::stdin())
    } else {
        Box::new(File::open(path)?)
    };
    let mut bytes = Vec::new();
    input.take(MAX as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX {
        return Err(invalid());
    }
    let mut data: serde_json::Value = match serde_json::from_slice::<serde_json::Value>(&bytes) {
        Ok(raw) if raw.get("samples").is_some() => return timeline::standalone(&raw, format),
        Ok(raw) if raw.get("start").is_some() => raw,
        _ => return case::emit(&bytes, format),
    };
    // The derived restart marker is not evidence. Recompute from the original rows.
    let fields = data.as_object_mut().ok_or_else(invalid)?;
    fields.remove("restart_evidence");
    fields.remove("coverage");
    serde_json::from_value::<Report>(data)
        .map_err(|_| invalid())?
        .emit(Some(format))
}

fn timestamp(text: &str) -> io::Result<OffsetDateTime> {
    OffsetDateTime::parse(text, &Rfc3339)
        .map(|t| t.to_offset(UtcOffset::UTC))
        .map_err(|_| invalid())
}

fn utc(time: OffsetDateTime) -> io::Result<String> {
    time.format(&Rfc3339).map_err(|_| invalid())
}

fn signal(event: &Event) -> Option<(&'static str, &'static str)> {
    Some(match (event.source.as_str(), event.id) {
        ("Microsoft-Windows-Kernel-Power", 41) => ("Kernel-Power", "异常重启标记"),
        ("EventLog", 6008) => ("EventLog", "上次关机异常"),
        ("Microsoft-Windows-WER-SystemErrorReporting", 1001) => ("WER", "错误检查记录"),
        ("Microsoft-Windows-WHEA-Logger", 1 | 17..=20 | 46 | 47) => ("WHEA-Logger", "硬件错误记录"),
        ("Display", 4101) => ("Display", "显示驱动恢复"),
        ("nvlddmkm", 153) => ("nvlddmkm", "显卡驱动事件"),
        ("disk" | "Disk", 7 | 51 | 153) => ("Disk", "存储设备事件"),
        ("kernel/Error" | "kernel/Fault", 0) => ("macOS kernel", "内核错误或故障"),
        (
            "kernel/priority-0" | "kernel/priority-1" | "kernel/priority-2" | "kernel/priority-3"
            | "kernel/priority-4",
            0,
        ) => ("Linux kernel", "内核警告或错误"),
        _ => return None,
    })
}

#[derive(Serialize)]
struct Finding {
    source: &'static str,
    id: u32,
    observation: &'static str,
    count: usize,
    latest_utc: String,
    event_index: usize,
}

#[derive(Serialize)]
struct Occurrence {
    source: &'static str,
    id: u32,
    utc: String,
    event_index: usize,
}

#[derive(Serialize)]
struct Summary<'a> {
    coverage: serde_json::Value,
    timeline_truncated: bool,
    hardware: Hardware<'a>,
    timeline: Vec<Occurrence>,
    platform: &'static str,
    start_utc: String,
    end_utc: String,
    driver_count: usize,
    event_count: usize,
    issues: Vec<&'static str>,
    findings: Vec<Finding>,
}

impl Report {
    pub(super) fn coverage(&self) -> serde_json::Value {
        let os = self
            .system
            .as_ref()
            .map(|s| s.os.as_str())
            .unwrap_or_default();
        let source = if os.contains("Windows") {
            "system"
        } else if os.starts_with("macOS ")
            || os.contains("Linux")
            || os.starts_with("Ubuntu ")
            || self.events.iter().any(|e| e.source.starts_with("kernel/"))
        {
            "kernel"
        } else {
            "unknown"
        };
        let mut reasons = Vec::new();
        let mut truncated = false;
        for issue in &self.issues {
            match issue.as_str() {
                "events_limit"
                | "restart_candidates_limit"
                | "before_limit"
                | "after_limit"
                | "drivers_limit"
                | "events_partial"
                | "collection_timed_out" => truncated = true,
                "events_unavailable"
                | "events_access_denied"
                | "no_visible_kernel_events"
                | "drivers_unavailable"
                | "restart_unavailable"
                | "message_unavailable" => (),
                _ => continue,
            }
            reasons.push(issue);
        }
        serde_json::json!({"source":source,"from":self.start,"to":self.end,"count":self.events.len(),"driver_count":self.drivers.len(),"truncated":truncated,"issues":reasons})
    }

    fn summary(&self) -> io::Result<Summary<'_>> {
        let start = timestamp(&self.start)?;
        let end = timestamp(&self.end)?;
        if start > end {
            return Err(invalid());
        }
        let mut issues = Vec::new();
        for issue in &self.issues {
            issues.push(match issue.as_str() {
                "system_unavailable" => "系统信息不可用",
                "drivers_unavailable" => "驱动信息不可用",
                "gpu_unavailable" => "显卡信息不可用",
                "events_access_denied" => "无权读取事件",
                "events_unavailable" => "事件不可用",
                "events_limit" => "系统事件仅取最近 100 条，另计重启上下文",
                "drivers_limit" => "驱动仅取前 512 项",
                "restart_candidates_limit" => "重启候选仅取最近 64 条",
                "before_limit" => "重启前仅取最近 50 条事件",
                "after_limit" => "重启后仅取最早 50 条事件",
                "restart_unavailable" => "重启标记不可用",
                "message_unavailable" => "部分事件正文不可用",
                "events_partial" => "仅获取部分事件",
                "collection_timed_out" => "采集超时",
                "no_visible_kernel_events" => "当前账户未看到内核事件",
                _ => "其他采集限制",
            });
        }
        let platform = match self.system.as_ref().map(|s| s.os.as_str()) {
            Some(s) if s.starts_with("macOS ") => "macOS",
            Some(s) if s.starts_with("Microsoft Windows") || s.starts_with("Windows ") => "Windows",
            Some(s) if s.contains("Linux") || s.starts_with("Ubuntu ") => "Linux",
            _ => "未知",
        };
        let mut timeline = Vec::new();
        let mut groups = BTreeMap::new();
        for (index, event) in self.events.iter().enumerate() {
            let Some((source, observation)) = signal(event) else {
                continue;
            };
            let Ok(at) = timestamp(&event.time) else {
                issues.push("事件时间无效");
                continue;
            };
            if at < start || at > end {
                issues.push("事件时间超出采集范围");
                continue;
            }
            timeline.push((at, index, source, event.id));
            let (count, latest, row) = groups
                .entry((source, event.id, observation))
                .or_insert((0, at, index));
            *count += 1;
            if at > *latest {
                *latest = at;
                *row = index;
            }
        }
        timeline.sort_unstable();
        let timeline_truncated = timeline.len() > 64;
        if timeline_truncated {
            timeline.drain(..timeline.len() - 64);
            issues.push("时间线仅展示最近 64 条已识别事件");
        }
        let timeline = timeline
            .into_iter()
            .map(|(at, event_index, source, id)| {
                Ok(Occurrence {
                    source,
                    id,
                    utc: utc(at)?,
                    event_index,
                })
            })
            .collect::<io::Result<_>>()?;
        issues.sort_unstable();
        issues.dedup();
        let mut findings = Vec::new();
        for ((source, id, observation), (count, latest, event_index)) in groups {
            findings.push(Finding {
                source,
                id,
                observation,
                count,
                latest_utc: utc(latest)?,
                event_index,
            });
        }
        Ok(Summary {
            coverage: self.coverage(),
            timeline_truncated,
            hardware: Hardware::new(self.system.as_ref(), &self.drivers),
            timeline,
            platform,
            start_utc: utc(start)?,
            end_utc: utc(end)?,
            driver_count: self.drivers.len(),
            event_count: self.events.len(),
            issues,
            findings,
        })
    }

    pub(crate) fn redacted(&self) -> io::Result<serde_json::Value> {
        Ok(serde_json::to_value(self.summary()?)?)
    }

    pub fn emit(&self, format: Option<Format>) -> io::Result<()> {
        match format {
            None => println!("{}", self.json()),
            Some(Format::Summary) => println!("{}", serde_json::to_string(&self.summary()?)?),
            Some(Format::Markdown) => self.summary()?.markdown(),
        }
        Ok(())
    }
}

impl Summary<'_> {
    fn markdown(&self) {
        println!("# MendLAN 维修报告\n\n**只读诊断（{}）**\n", self.platform);
        println!(
            "采集时段为 {} 至 {}（UTC）。共取得 {} 条驱动记录、{} 条事件。\n",
            self.start_utc, self.end_utc, self.driver_count, self.event_count
        );
        println!(
            "事件来源 {}，采集截断 {}。\n",
            self.coverage["source"].as_str().unwrap_or("unknown"),
            if self.coverage["truncated"] == true {
                "是"
            } else {
                "未报告"
            }
        );
        let hw = &self.hardware;
        if let Some(build) = hw.build {
            println!("系统构建版本 {build}\n");
        }
        if let Some(bytes) = hw.memory_bytes {
            println!("物理内存 {:.1} GiB\n", bytes as f64 / 1073741824.0);
        }
        for name in hw.cpu.iter().chain(&hw.gpu) {
            println!("- {name}");
        }
        for d in &hw.drivers {
            println!("- {} {}", d.name, d.version.as_deref().unwrap_or_default());
        }
        if !self.issues.is_empty() {
            println!("**采集限制**　{}。\n", self.issues.join("、"));
        }
        println!("## 可复核线索\n");
        if self.findings.is_empty() {
            println!("没有匹配预设规则的事件。现有证据不足以排除故障。");
        } else {
            println!(
                "| 观察 | 来源 | ID | 次数 | 最近记录（UTC） | 原始 JSON |\n|---|---|---|---|---|---|"
            );
            for f in &self.findings {
                let id = if f.id == 0 {
                    "—".into()
                } else {
                    f.id.to_string()
                };
                println!(
                    "| {} | {} | {} | {} | {} | `events[{}]` |",
                    f.observation, f.source, id, f.count, f.latest_utc, f.event_index
                );
            }
            println!("\n各行按来源和事件编号汇总，次数可能对应同一故障。原始事件下标从 0 开始。");
        }
        if !self.timeline.is_empty() {
            println!("\n## 已识别事件时间线（UTC）\n");
            for item in &self.timeline {
                println!(
                    "- {} {} {} `events[{}]`",
                    item.utc, item.source, item.id, item.event_index
                );
            }
        }
        println!(
            "\n## 建议复核\n\n先与机主核对故障时间和现象，再在本机查阅对应时段的原始记录。仅凭这些记录无法确定根因或确认已修复。\n\n本报告省略原始日志正文，保留部分硬件规格、驱动和 UTC 时间。分享前请征得机主同意。"
        );
    }
}
