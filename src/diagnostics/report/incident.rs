//! One bounded UTC window over redacted observations. Never infer cause from timing.
use super::{
    Format,
    case::{self, ParsedCase},
    invalid, timestamp, utc,
};
use crate::diagnostics::{
    inspect::{self, Topic},
    logs::Query,
};
use clap::Parser;
use serde_json::{Value, json};
use std::{io, path::Path};
use time::{Duration, OffsetDateTime};

pub(crate) struct Window {
    at: OffsetDateTime,
    from: OffsetDateTime,
    to: OffsetDateTime,
}

fn category(row: &Value) -> &'static str {
    if row["sample"].is_object() {
        return "performance";
    }
    match (
        row["source"].as_str().unwrap_or_default(),
        row["id"].as_u64(),
    ) {
        ("boot", _) => "boot",
        ("Kernel-Power" | "Microsoft-Windows-Kernel-Power", Some(41))
        | ("EventLog", Some(6008)) => "unexpected_shutdown",
        ("WER" | "Microsoft-Windows-WER-SystemErrorReporting", Some(1001)) | ("BugCheck", _) => {
            "bugcheck"
        }
        ("WHEA-Logger" | "Microsoft-Windows-WHEA-Logger", Some(1 | 17..=20 | 46 | 47)) => {
            "hardware"
        }
        ("Display", Some(4101)) | ("nvlddmkm", Some(153)) => "graphics",
        ("Disk" | "disk", Some(7 | 51 | 153)) => "storage",
        ("Application Error", Some(1000))
        | ("Application Hang", Some(1002))
        | ("Windows Error Reporting", Some(1001)) => "application",
        ("kernel" | "macOS kernel" | "Linux kernel", _) => "kernel",
        ("file_modified", _) => "crash_file",
        _ => "other",
    }
}

impl Window {
    pub(crate) fn new(at: &str, minutes: u16) -> io::Result<Self> {
        let at = timestamp(at)?;
        if !(1..=1440).contains(&minutes) {
            return Err(invalid());
        }
        let radius = Duration::minutes(minutes.into());
        let from = at.checked_sub(radius).ok_or_else(invalid)?;
        let to = at.checked_add(radius).ok_or_else(invalid)?;
        if from.year() < 1970 || to.year() > 9998 {
            return Err(invalid());
        }
        Ok(Self { at, from, to })
    }

    fn local(&self) -> io::Result<ParsedCase> {
        let mut bytes = Vec::new();
        let mut id = 0;
        let mut session = [0; 16];
        getrandom::fill(&mut session).map_err(io::Error::other)?;
        let session = format!("{:032x}", u128::from_be_bytes(session));
        let mut add = |kind: &str, result: io::Result<Value>| -> io::Result<()> {
            id += 1;
            let mut row = json!({"id":id,"kind":kind,"session":session,"recorded_utc":utc(OffsetDateTime::now_utc())?});
            match result {
                Ok(mut data) => {
                    data["platform"] = json!(std::env::consts::OS);
                    row["event"] = json!("completed");
                    row["result"] = data;
                }
                Err(e) => {
                    row["event"] = json!("failed");
                    row["reason"] = json!(inspect::reason(&e));
                    row["result"] = Value::Null;
                }
            }
            serde_json::to_writer(&mut bytes, &row)?;
            bytes.push(b'\n');
            Ok(())
        };
        let from = utc(self.from)?;
        let to = utc(self.to)?;
        for channel in ["system", "application"] {
            if channel == "application" && !cfg!(windows) {
                continue;
            }
            let mut args = vec![
                "logs",
                "--from",
                &from,
                "--to",
                &to,
                "--channel",
                channel,
                "--limit",
                "20",
            ];
            if channel == "application" {
                args.extend(["--level", "info", "--id", "1000,1001,1002"]);
            }
            let q = Query::try_parse_from(args).map_err(|_| invalid())?;
            add("logs", q.resolve().and_then(|w| w.run(&|| false)))?;
        }
        for topic in [Topic::System, Topic::Crash] {
            add(topic.name(), inspect::inspect(topic, &|| false))?;
        }
        case::parse(&bytes)
    }

    pub(crate) fn cached(&self, bytes: &[u8]) -> io::Result<Value> {
        self.summarize(&case::parse(bytes)?)
    }

    fn summarize(&self, case: &ParsedCase) -> io::Result<Value> {
        let mut rows = Vec::new();
        let mut coverage = Vec::new();
        for rec in &case.records {
            let kind = rec.kind.as_str();
            if !matches!(kind, "system" | "logs" | "diagnose" | "crash" | "monitor") {
                continue;
            }
            let d = &rec.data;
            let mut issues = Vec::new();
            for data in [d, &d["coverage"]] {
                if let Some(issue) = data["issue"].as_str() {
                    issues.push(issue);
                }
                for item in data["issues"].as_array().into_iter().flatten() {
                    if let Some(issue) = item.as_str() {
                        issues.push(issue);
                    }
                }
                if data["truncated"] == true {
                    issues.push("truncated");
                }
            }
            if d["has_more"] == true || d["query"]["page"].as_u64().is_some_and(|n| n > 1) {
                issues.push("partial_page");
            }

            if d["bugchecks_truncated"] == true
                || (d["bugchecks"].as_array().is_some_and(|a| a.len() >= 16)
                    && d["bugchecks_truncated"] != false)
            {
                issues.push("bugchecks_limit");
            }
            let mut add = |at: OffsetDateTime, mut value: Value| -> io::Result<()> {
                if at >= self.from && at < self.to {
                    value["utc"] = json!(utc(at)?);
                    value["offset_ms"] = json!((at - self.at).whole_milliseconds());
                    value["category"] = json!(category(&value));
                    value["task"] = json!(rec.id);
                    value["kind"] = json!(kind);
                    rows.push((at, value));
                }
                Ok(())
            };
            let mut channel = None;
            if rec.event == "completed" {
                match kind {
                    "logs" | "diagnose" => {
                        let scope = &d["coverage"];
                        let query = &d["query"];
                        channel = scope["source"].as_str().or(query["channel"].as_str());
                        let start = scope["from"]
                            .as_str()
                            .or(query["from"].as_str())
                            .or(d["start_utc"].as_str());
                        let end = scope["to"]
                            .as_str()
                            .or(query["to"].as_str())
                            .or(d["end_utc"].as_str());
                        match (start, end) {
                            (Some(a), Some(b))
                                if timestamp(a)? <= self.from && timestamp(b)? >= self.to => {}
                            _ => issues.push("window_incomplete"),
                        }
                        if kind == "diagnose" && d["timeline_truncated"] == true {
                            issues.push("timeline_limit");
                        }
                        let mut seen = 0;
                        for marker in case.markers.iter().filter(|m| m.task == rec.id) {
                            seen += 1;
                            add(
                                marker.at,
                                json!({"source":marker.source,"id":marker.id,"level":marker.level}),
                            )?;
                        }
                        if kind == "logs" && d["events"].as_array().is_some_and(|a| a.len() != seen)
                        {
                            issues.push("invalid_event");
                        }
                        if kind == "diagnose" && seen == 0 {
                            for item in d["findings"].as_array().into_iter().flatten() {
                                issues.push("summary_only");
                                if let Some(at) = item["latest_utc"].as_str() {
                                    add(
                                        timestamp(at)?,
                                        json!({"source":item["source"].as_str(),"id":item["id"].as_u64(),"latest_only":true}),
                                    )?;
                                }
                            }
                        }
                    }
                    "system" => {
                        if let Some(at) = d["boot_utc"].as_str() {
                            add(timestamp(at)?, json!({"source":"boot"}))?;
                        } else {
                            issues.push("boot_unavailable");
                        }
                    }
                    "crash" => {
                        if let Some(items) = d["bugchecks"].as_array() {
                            for item in items {
                                if let Some(at) = item["time_utc"].as_str() {
                                    add(
                                        timestamp(at)?,
                                        json!({"source":"BugCheck","code":item["code"].as_u64(),"stop_name":item["stop_name"],"observed_count":item["observed_count"]}),
                                    )?;
                                } else {
                                    issues.push("invalid_event");
                                }
                            }
                        }
                        if let Some(files) = d["crash_files"].as_array() {
                            for file in files {
                                if let Some(at) = file["time_utc"].as_str() {
                                    add(
                                        timestamp(at)?,
                                        json!({"source":"file_modified","file_type":file["file_type"]}),
                                    )?;
                                } else {
                                    issues.push("invalid_event");
                                }
                            }
                        } else if let Some(at) = d["latest_modified_utc"].as_str() {
                            add(
                                timestamp(at)?,
                                json!({"source":"file_modified","latest_only":true}),
                            )?;
                            issues.push("summary_only");
                        } else if !d["bugchecks"].is_array() {
                            issues.push("no_crash_times");
                        }
                    }
                    "monitor" => {
                        let start = timestamp(d["start_utc"].as_str().ok_or_else(invalid)?)?;
                        let end = start
                            .checked_add(Duration::seconds(
                                d["duration"].as_i64().ok_or_else(invalid)?,
                            ))
                            .ok_or_else(invalid)?;
                        if start > self.from || end < self.to {
                            issues.push("window_incomplete");
                        }
                        for sample in d["samples"].as_array().ok_or_else(invalid)? {
                            let at = start
                                .checked_add(Duration::milliseconds(
                                    sample["offset_ms"].as_i64().ok_or_else(invalid)?,
                                ))
                                .ok_or_else(invalid)?;
                            if at >= self.from && at < self.to && !sample["issue"].is_null() {
                                issues.push("sample_issue");
                            }
                            add(at, json!({"sample":sample}))?;
                        }
                    }
                    _ => unreachable!(),
                }
            }
            issues.sort_unstable();
            issues.dedup();
            coverage.push(json!({"task":rec.id,"kind":kind,"channel":channel,"state":rec.event,"limited":!issues.is_empty(),"issues":issues}));
        }
        if coverage.is_empty() {
            return Err(invalid());
        }
        let total = rows.len();
        rows.sort_by_key(|(at, _)| ((*at - self.at).abs(), *at));
        rows.truncate(64);
        rows.sort_by_key(|(at, _)| *at);
        let timeline: Vec<_> = rows.into_iter().map(|(_, v)| v).collect();
        Ok(
            json!({"at":utc(self.at)?,"from":utc(self.from)?,"to":utc(self.to)?,"platform":case.platform,
            "legacy_unverified":case.legacy_unverified,"coverage":coverage,"timeline":timeline,
            "observations":total,"truncated":total>64}),
        )
    }
}

fn markdown(r: &Value) {
    println!(
        "# MendLAN 故障时间线\n\n目标 {}，UTC 范围 [{}，{})。时间接近不能证明因果，重叠来源可能重复记录同一事件。",
        r["at"], r["from"], r["to"]
    );
    if r["legacy_unverified"] == true {
        println!("旧版记录无法验证是否来自同一设备。");
    }
    println!("\n## 采集范围");
    for c in r["coverage"].as_array().unwrap() {
        println!(
            "- 任务 {} {} {} {}，限制 `{}`",
            c["task"],
            c["kind"].as_str().unwrap(),
            c["channel"].as_str().unwrap_or(""),
            c["state"].as_str().unwrap(),
            c["issues"]
        );
    }
    if r["truncated"] == true {
        println!("\n仅显示最接近目标时间的 64 条观测。");
    }
    println!("\n## 观测");
    if r["observations"] == 0 {
        println!("窗口内没有可用记录，不能据此排除故障。");
    }
    for v in r["timeline"].as_array().unwrap() {
        let mut detail = String::new();
        if let Some(id) = v["id"].as_u64() {
            detail = format!("事件 {id}");
        }
        if let Some(code) = v["code"].as_u64() {
            detail = format!("0x{code:08X}");
            if let Some(name) = v["stop_name"].as_str() {
                detail.push(' ');
                detail.push_str(name);
            }
            if let Some(count) = v["observed_count"].as_u64().filter(|n| *n > 1) {
                detail.push_str(&format!("（该快照内同码 {count} 次）"));
            }
        }
        if let Some(kind) = v["file_type"].as_str() {
            detail = format!("{kind} 文件修改时间");
        }
        if v["sample"].is_object() {
            detail = format!("`{}`", v["sample"]);
        }
        if v["latest_only"] == true {
            detail.push_str("（仅最新记录）");
        }
        println!(
            "- {}  ({} ms)  任务 {} {}  {}  {} {}",
            v["utc"].as_str().unwrap(),
            v["offset_ms"],
            v["task"],
            v["kind"].as_str().unwrap(),
            v["category"].as_str().unwrap(),
            v["source"].as_str().unwrap_or(""),
            detail
        );
    }
}

pub fn run(at: &str, minutes: u16, input: Option<&Path>, format: Format) -> io::Result<()> {
    let window = Window::new(at, minutes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "use an RFC3339 timestamp with offset and a window of 1-1440 minutes per side",
        )
    })?;
    let data = match input {
        Some(path) => case::read_case_file(path)?,
        None => window.local()?,
    };
    let report = window.summarize(&data)?;
    match format {
        Format::Markdown => markdown(&report),
        Format::Summary => println!("{report}"),
    }
    Ok(())
}
