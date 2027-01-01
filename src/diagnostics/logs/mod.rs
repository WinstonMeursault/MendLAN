//! Bounded log windows. Resolve relative time on the owner before approval.
use clap::{Parser, ValueEnum};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io;
use time::{Duration, OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ValueEnum, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    System,
    Application,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, ValueEnum, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Critical,
    Error,
    #[value(alias = "warn")]
    Warning,
    Info,
    All,
}

/// Managed requests cannot supply a cursor, page number or message flag.
#[derive(clap::Args, Debug, Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Index {
    /// Last 1-720 hours (default 24)
    #[arg(long)]
    hours: Option<u16>,
    /// Inclusive UTC date or timestamp with offset
    #[arg(long)]
    from: Option<String>,
    /// Inclusive UTC date or exclusive timestamp with offset
    #[arg(long)]
    to: Option<String>,
    /// Timestamp with offset, e.g. 2026-12-20T15:32:00+08:00
    #[arg(long)]
    around: Option<String>,
    /// Minutes on each side of --around (default 10)
    #[arg(long)]
    minutes: Option<u16>,
    #[arg(long, value_enum, default_value = "system")]
    channel: Channel,
    /// Include this severity and higher (case insensitive, WARN = warning)
    #[arg(long, value_enum, ignore_case = true, default_value = "warning")]
    level: Level,
    #[arg(long)]
    source: Option<String>,
    #[arg(long, value_delimiter = ',')]
    #[serde(default)]
    id: Vec<u16>,
    #[arg(long, default_value_t = 10)]
    limit: u16,
}

impl Index {
    pub fn query(self) -> Query {
        Query {
            cursor: None,
            hours: self.hours,
            from: self.from,
            to: self.to,
            around: self.around,
            minutes: self.minutes,
            channel: self.channel,
            level: self.level,
            source: self.source,
            id: self.id,
            page: 1,
            limit: self.limit,
            messages: false,
        }
    }

    pub fn valid(&self) -> bool {
        self.clone().query().resolve_for(false).is_ok()
    }
}

#[derive(Parser, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    /// Resume next_cursor without other filters. Repeat --messages for a text page.
    #[arg(long,conflicts_with_all=["hours","from","to","around","minutes","channel","level","source","id","page","limit"])]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Last 1-720 hours (default 24)
    #[arg(long)]
    hours: Option<u16>,
    /// Inclusive UTC date or timestamp with offset
    #[arg(long)]
    from: Option<String>,
    /// Inclusive UTC date or exclusive timestamp with offset
    #[arg(long)]
    to: Option<String>,
    /// Timestamp with offset, e.g. 2026-12-20T15:32:00+08:00
    #[arg(long)]
    around: Option<String>,
    /// Minutes on each side of --around (default 10)
    #[arg(long)]
    minutes: Option<u16>,
    #[arg(long, value_enum, default_value = "system")]
    channel: Channel,
    /// Include this severity and higher (case insensitive, WARN = warning)
    #[arg(long, value_enum, ignore_case = true, default_value = "warning")]
    level: Level,
    #[arg(long)]
    source: Option<String>,
    #[arg(long, value_delimiter = ',')]
    id: Vec<u16>,
    #[arg(long, default_value_t = 1)]
    page: u16,
    #[arg(long, default_value_t = 10)]
    limit: u16,
    /// Include sensitive message excerpts. Requires separate owner consent remotely.
    #[arg(long)]
    pub messages: bool,
}

#[derive(Debug)]
pub struct Window {
    fingerprint: Option<String>,
    query: Query,
    start: OffsetDateTime,
    end: OffsetDateTime,
}
fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "invalid log window or filter; use logs --help",
    )
}
fn utc(at: OffsetDateTime) -> String {
    at.to_offset(UtcOffset::UTC).format(&Rfc3339).unwrap()
}
fn timestamp(text: &str) -> io::Result<OffsetDateTime> {
    OffsetDateTime::parse(text, &Rfc3339)
        .ok()
        .and_then(|v| v.checked_to_offset(UtcOffset::UTC))
        .ok_or_else(invalid)
}
fn boundary(text: &str, end: bool) -> io::Result<OffsetDateTime> {
    if text.len() == 10 {
        let t = timestamp(&format!("{text}T00:00:00Z"))?;
        return t
            .checked_add(Duration::days(i64::from(end)))
            .ok_or_else(invalid);
    }
    timestamp(text)
}

impl Query {
    pub fn broad_level(&self) -> bool {
        matches!(self.level, Level::Info | Level::All)
    }
    pub fn resolve(self) -> io::Result<Window> {
        self.resolve_for(cfg!(unix))
    }

    // The operator and owner may use different OSes. Only the owner enforces kernel-only filters.
    fn resolve_for(self, kernel_only: bool) -> io::Result<Window> {
        if let Some(token) = &self.cursor {
            if token.len() > 1200 || !token.is_ascii() {
                return Err(invalid());
            }
            let (hash, hex) = token.split_once('.').ok_or_else(invalid)?;
            if hash.len() != 64
                || !hash.bytes().all(|b| b.is_ascii_hexdigit())
                || !hex.len().is_multiple_of(2)
            {
                return Err(invalid());
            }
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| invalid()))
                .collect::<io::Result<Vec<_>>>()?;
            let q: Query = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
            if q.cursor.is_some() || q.from.is_none() || q.page < 2 || q.messages != self.messages {
                return Err(invalid());
            }
            let mut window = q.resolve_for(kernel_only)?;
            window.fingerprint = Some(hash.into());
            return Ok(window);
        }
        let now = OffsetDateTime::now_utc();
        let (start, end) = match (&self.from, &self.to, &self.around, self.hours, self.minutes) {
            (None, None, None, h, None) => {
                let hours = h.unwrap_or(24);
                if !(1..=720).contains(&hours) || self.page != 1 {
                    return Err(invalid());
                }
                (now - Duration::hours(hours.into()), now)
            }
            (Some(a), Some(b), None, None, None) => (boundary(a, false)?, boundary(b, true)?),
            (None, None, Some(at), None, m) => {
                let minutes = m.unwrap_or(10);
                if !(1..=1440).contains(&minutes) {
                    return Err(invalid());
                }
                let mid = timestamp(at)?;
                let d = Duration::minutes(minutes.into());
                (
                    mid.checked_sub(d).ok_or_else(invalid)?,
                    mid.checked_add(d).ok_or_else(invalid)?,
                )
            }
            _ => return Err(invalid()),
        };
        if start.year() < 1970
            || end.year() > 9998
            || start >= end
            || end - start > Duration::days(30)
            || !(1..=20).contains(&self.limit)
            || self.page == 0
            || u32::from(self.page - 1) * u32::from(self.limit) >= 500
            || self.id.len() > 16
            || self.source.as_ref().is_some_and(|s| !valid_source(s))
        {
            return Err(invalid());
        }
        if kernel_only
            && (self.channel != Channel::System
                || !self.id.is_empty()
                || self
                    .source
                    .as_ref()
                    .is_some_and(|s| !s.eq_ignore_ascii_case("kernel")))
        {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Ok(Window {
            fingerprint: None,
            query: self,
            start,
            end,
        })
    }
}

fn valid_source(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.trim() == s
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" ._-()".contains(&b))
}

#[derive(Deserialize)]
struct Row {
    #[serde(default)]
    record: String,
    time: String,
    source: String,
    id: u32,
    level: u8,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    clipped: bool,
}

impl Window {
    pub fn scope(&self) -> Value {
        let q = &self.query;
        json!({"from":utc(self.start),"to":utc(self.end),"channel":q.channel,"level":q.level,
            "source":q.source,"id":q.id,"page":q.page,"limit":q.limit,"messages":q.messages})
    }

    fn page(&self, rows: Vec<Row>, mut issues: Vec<String>) -> Value {
        let q = &self.query;
        let mut matched = vec![];
        for row in rows {
            let Ok(at) = timestamp(&row.time) else {
                issues.push("invalid_time".into());
                continue;
            };
            if at >= self.start
                && at < self.end
                && (q.id.is_empty() || q.id.iter().any(|id| u32::from(*id) == row.id))
                && q.source
                    .as_ref()
                    .is_none_or(|s| s.eq_ignore_ascii_case(&row.source))
                && (q.level == Level::All || (row.level > 0 && row.level <= q.level as u8 + 1))
            {
                matched.push((at, row));
            }
        }
        matched.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let offset = usize::from((q.page - 1) * q.limit);
        let limit = usize::from(q.limit).min(500 - offset);
        // Re-read the bounded index, never cache text or reuse the previous grant.
        let mut scope = self.scope();
        let fingerprint = |scope: &Value, end: usize| {
            let mut hash = Sha256::new();
            hash.update(scope.to_string());
            for (_, r) in matched.iter().take(end + 1) {
                hash.update(
                    serde_json::to_vec(&(&r.record, &r.time, &r.source, r.id, r.level)).unwrap(),
                );
            }
            format!("{:x}", hash.finalize())
        };
        let stale = self
            .fingerprint
            .as_ref()
            .is_some_and(|expected| expected != &fingerprint(&scope, offset));
        if stale {
            issues.push("cursor_stale".into());
        }
        let more = !stale && matched.len() > offset + limit;
        let can_page = more && offset + limit < 500;
        let next_cursor = can_page.then(|| {
            use std::fmt::Write;
            scope["page"] = json!(q.page + 1);
            let mut token = format!("{}.", fingerprint(&scope, offset + limit));
            for b in scope.to_string().bytes() {
                write!(token, "{b:02x}").unwrap();
            }
            token
        });
        if more && !can_page {
            issues.push("page_limit".into());
        }
        if stale {
            matched.clear();
        }
        let mut events = vec![];
        for (at, row) in matched.into_iter().skip(offset).take(limit) {
            let source = if valid_source(&row.source) {
                &row.source
            } else {
                "other"
            };
            let mut event = json!({"time":utc(at),"source":source,"id":row.id,"level":row.level});
            if q.messages {
                let mut msg = row.message.unwrap_or_default();
                let mut clipped = row.clipped;
                while serde_json::to_vec(&msg).unwrap().len() > 680 {
                    msg.truncate(msg.floor_char_boundary(msg.len() * 9 / 10));
                    clipped = true;
                }
                event["message"] = json!(msg);
                event["message_truncated"] = json!(clipped);
            }
            events.push(event);
        }
        issues.sort_unstable();
        issues.dedup();
        let source = if cfg!(unix) {
            "kernel"
        } else if q.channel == Channel::Application {
            "application"
        } else {
            "system"
        };
        let coverage = json!({"source":source,"from":utc(self.start),"to":utc(self.end),"count":events.len(),
            "truncated":issues.iter().any(|i|matches!(i.as_str(),"cursor_stale"|"scan_limit"|"page_limit"|"events_partial"|"invalid_time")),"issues":issues});
        json!({"query":self.scope(),"coverage":coverage,"events":events,"next_cursor":next_cursor,"next_page":can_page.then_some(q.page+1),
            "has_more":more,"truncated":!issues.is_empty(),"issues":issues})
    }

    pub fn run(&self, cancel: &dyn Fn() -> bool) -> io::Result<Value> {
        if cancel() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let mut issues = vec![];
        let rows = self.read(cancel, &mut issues)?;
        if cancel() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let page = self.page(rows, issues);
        if serde_json::to_vec(&page)?.len() > 20 * 1024 {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        Ok(page)
    }
}

#[cfg(windows)]
impl Window {
    fn read(&self, cancel: &dyn Fn() -> bool, issues: &mut Vec<String>) -> io::Result<Vec<Row>> {
        let mut cmd = crate::privilege::powershell()?;
        cmd.arg(include_str!("windows.ps1"))
            .env("MENDLAN_QUERY", self.scope().to_string())
            .env("MENDLAN_FROM", utc(self.start))
            .env("MENDLAN_TO", utc(self.end));
        let bytes = super::capture(
            &mut cmd,
            std::time::Instant::now() + std::time::Duration::from_secs(45),
            cancel,
        )?;
        #[derive(Deserialize)]
        struct Batch {
            rows: Vec<Row>,
            issues: Vec<String>,
        }
        let result: Batch = serde_json::from_slice(&bytes)?;
        if result.issues.iter().any(|s| s == "access_denied") {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        issues.extend(result.issues);
        Ok(result.rows)
    }
}

#[cfg(unix)]
impl Window {
    fn read(&self, cancel: &dyn Fn() -> bool, issues: &mut Vec<String>) -> io::Result<Vec<Row>> {
        use std::time::{Duration, Instant};
        let deadline = Instant::now() + Duration::from_secs(45);
        #[cfg(target_os = "macos")]
        if matches!(self.query.level, Level::Warning | Level::Info | Level::All) {
            issues.push("warning_level_unavailable".into());
        }
        let events = super::unix::kernel(
            self.start,
            self.end,
            self.query.level,
            deadline,
            cancel,
            issues,
        )?;
        if events.len() >= 501 {
            issues.push("scan_limit".into())
        }
        Ok(events
            .into_iter()
            .map(|event| {
                let level = match event.source.as_str() {
                    "kernel/Fault" | "kernel/priority-0" | "kernel/priority-1"
                    | "kernel/priority-2" => 1,
                    "kernel/Error" | "kernel/priority-3" => 2,
                    "kernel/priority-4" => 3,
                    "kernel/Default" | "kernel/Info" | "kernel/priority-5"
                    | "kernel/priority-6" => 4,
                    "kernel/Debug" | "kernel/priority-7" => 5,
                    _ => 0,
                };
                Row {
                    record: event.record,
                    time: event.time,
                    source: "kernel".into(),
                    id: 0,
                    level,
                    clipped: event.message.chars().count() >= 1024,
                    message: Some(event.message),
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn query(args: &str) -> io::Result<Window> {
        Query::try_parse_from(args.split_whitespace())
            .map_err(|_| invalid())?
            .resolve()
    }
    #[test]
    fn inclusive_levels_and_aliases() {
        for (arg, canonical, count) in [
            ("CRITICAL", "critical", 1),
            ("eRror", "error", 2),
            ("WARN", "warning", 3),
            ("WARNING", "warning", 3),
            ("INFO", "info", 4),
            ("ALL", "all", 6),
        ] {
            let w = query(&format!(
                "logs --from 2026-12-01 --to 2026-12-01 --level {arg}"
            ))
            .unwrap();
            let rows = (0..=5).map(|n| row("01T00:00:00", n)).collect();
            let page = w.page(rows, vec![]);
            assert_eq!(page["query"]["level"], canonical);
            assert_eq!(page["events"].as_array().unwrap().len(), count);
        }
        assert!(query("logs --level verbose").is_err());
        assert_eq!(query("logs").unwrap().scope()["level"], "warning");
    }
    #[test]
    fn ranges_and_filters() {
        let w = query("logs --around 2026-12-20T15:32:00+08:00 --minutes 10").unwrap();
        assert_eq!(w.scope()["from"], "2026-12-20T07:22:00Z");
        assert_eq!(w.scope()["to"], "2026-12-20T07:42:00Z");
        let w = query("logs --from 2024-02-29 --to 2024-02-29").unwrap();
        assert_eq!(w.scope()["to"], "2024-03-01T00:00:00Z");
        for bad in [
            "--hours 721",
            "--hours 0",
            "--minutes 5",
            "--from 2026-01-01",
            "--from 2026-02-02 --to 2026-01-01",
            "--from 2026-01-01 --to 2026-02-02",
            "--around 2026-12-20T13:20:00",
            "--source *",
            "--page 0",
            "--limit 21",
            "--page 2",
            "--around 2026-12-20T13:00:00Z --hours 2",
            "--channel security",
        ] {
            assert!(query(&format!("logs {bad}")).is_err(), "{bad}")
        }
    }
    #[test]
    fn cursor_pins_filters_and_detects_changed_records() {
        let first =
            query("logs --from 2026-12-01 --to 2026-12-01 --level INFO --limit 1 --messages")
                .unwrap();
        let rows = || {
            vec![
                row("01T04:00:00", 2),
                row("01T03:00:00", 4),
                row("01T03:00:00", 1),
            ]
        };
        let page = first.page(rows(), vec![]);
        let token = page["next_cursor"].as_str().unwrap();
        let args = format!("logs --cursor {token}");
        assert!(query(&args).is_err());
        let args = format!("{args} --messages");
        assert!(query(&format!("{args} --level error")).is_err());
        assert!(query("logs --cursor invalid").is_err());
        let next = query(&args).unwrap();
        assert_eq!(next.scope()["page"], 2);
        assert_eq!(next.scope()["level"], "info");
        assert_eq!(next.page(rows(), vec![])["events"][0]["level"], 4);
        let mut changed = rows();
        changed.remove(0);
        for _ in 0..2 {
            let page = next.page(changed, vec![]);
            assert_eq!(page["issues"][0], "cursor_stale");
            assert_eq!(page["events"], json!([]));
            changed = rows();
            changed.push(row("01T05:00:00", 1));
        }
    }
    #[test]
    fn last_partial_page_is_reachable() {
        let args = "logs --from 2026-12-01 --to 2026-12-01 --limit 7 --page";
        let rows = |n| (0..n).map(|_| row("01T00:00:00", 2)).collect();
        let first = query(&format!("{args} 71")).unwrap();
        assert_eq!(first.page(rows(497), vec![])["has_more"], false);
        assert_eq!(first.page(rows(498), vec![])["next_page"], 72);
        let last = query(&format!("{args} 72")).unwrap();
        let page = last.page(rows(500), vec![]);
        assert_eq!(page["events"].as_array().unwrap().len(), 3);
        assert_eq!(page["coverage"]["count"], 3);
        assert_eq!(page["truncated"], false);
        assert_eq!(last.page(rows(501), vec![])["truncated"], true);
        assert!(query(&format!("{args} 73")).is_err());
    }

    #[test]
    fn id_source_and_scan_limit() {
        let mut w = query("logs --from 2026-12-01 --to 2026-12-01 --limit 20 --page 25").unwrap();
        w.query.id = vec![4101, 153];
        w.query.source = Some("display".into());
        let mut rows = vec![row("01T04:00:00", 2)];
        for _ in 0..501 {
            let mut r = row("01T03:00:00", 2);
            r.source = "Display".into();
            r.id = 4101;
            rows.push(r);
        }
        let page = w.page(rows, vec![]);
        assert_eq!(page["events"].as_array().unwrap().len(), 20);
        assert_eq!(page["events"][0]["id"], 4101);
        assert_eq!(page["has_more"], true);
        assert_eq!(page["truncated"], true);
        assert!(page["next_page"].is_null());
    }
    fn row(time: &str, level: u8) -> Row {
        Row {
            record: String::new(),
            time: format!("2026-12-{time}Z"),
            level,
            source: "kernel".into(),
            id: 0,
            message: Some("隐私".repeat(600)),
            clipped: false,
        }
    }
    #[test]
    fn window_is_half_open_and_messages_are_opt_in() {
        let rows = || {
            vec![
                row("01T00:00:00", 2),
                row("01T04:00:00", 1),
                row("01T05:00:00", 3),
                row("02T00:00:00", 2),
            ]
        };
        let args = "logs --from 2026-12-01 --to 2026-12-01 --level error --limit 1";
        let first = query(args).unwrap().page(rows(), vec![]);
        assert_eq!(first["events"][0]["level"], 1);
        assert_eq!(first["next_page"], 2);
        assert!(!first.to_string().contains("隐私"));
        let next = query(&format!("{args} --page 2 --messages"))
            .unwrap()
            .page(rows(), vec![]);
        assert_eq!(next["events"][0]["level"], 2);
        assert_eq!(next["events"][0]["message_truncated"], true);
        assert!(next["next_page"].is_null());
    }
}
