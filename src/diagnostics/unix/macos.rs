use super::*;

pub(super) fn system(p: &Probe) -> io::Result<System> {
    let sysctl = |name| p.read("/usr/sbin/sysctl", &["-n", name]);
    let displays = p
        .read(
            "/usr/sbin/system_profiler",
            &["SPDisplaysDataType", "-json"],
        )
        .unwrap_or_default();
    let data: Value = serde_json::from_str(&displays).unwrap_or_default();
    let gpu = data["SPDisplaysDataType"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| Some(Some(d["sppci_model"].as_str()?.to_string())))
        .collect();
    Ok(System {
        os: format!(
            "macOS {}",
            p.read("/usr/bin/sw_vers", &["-productVersion"])?
        ),
        build: p.read("/usr/bin/sw_vers", &["-buildVersion"])?,
        model: sysctl("hw.model").ok(),
        memory_bytes: sysctl("hw.memsize")?.parse().ok(),
        cpu: vec![Some(sysctl("machdep.cpu.brand_string")?)],
        gpu,
    })
}
pub(super) fn drivers(p: &Probe) -> io::Result<Vec<Driver>> {
    let rows = p.read("/usr/bin/kmutil", &["showloaded", "--list-only"])?;
    Ok(rows
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let name = fields.nth(5)?;
            let version = fields.next()?.strip_prefix('(')?.strip_suffix(')')?;
            Some(Driver {
                name: name.into(),
                version: Some(version.into()),
            })
        })
        .take(512)
        .collect())
}

fn parse(row: &Value) -> Option<Event> {
    let t = row["timestamp"].as_str()?.strip_suffix("+0000")?;
    let message = row["eventMessage"].as_str()?.chars().take(1024).collect();
    Some(Event {
        time: format!("{}Z", t.replace(' ', "T")),
        source: format!("kernel/{}", row["messageType"].as_str()?),
        id: 0,
        message,
    })
}

pub(super) fn events(
    p: &Probe,
    start: OffsetDateTime,
    end: OffsetDateTime,
    issues: &mut Vec<String>,
) -> io::Result<Vec<Event>> {
    // Search newest first so busy machines do not scan days of Unified Log to fill 100 slots.
    let mut until = end;
    let mut result = vec![];
    let mut seconds = 30;
    while until > start && result.len() < 100 {
        let from = start.max(until - time::Duration::seconds(seconds));
        let rows = p.read(
            "/usr/bin/log",
            &[
                "show",
                "--style",
                "ndjson",
                "--timezone",
                "UTC",
                "--no-backtrace",
                "--start",
                &format!("@{}", from.unix_timestamp()),
                "--end",
                &format!("@{}", until.unix_timestamp()),
                "--predicate",
                r#"process == "kernel" AND (messageType == error OR messageType == fault)"#,
            ],
        );
        let Ok(rows) = rows else {
            if result.is_empty() {
                return Err(io::Error::other("unavailable log"));
            }
            issues.push("events_partial".into());
            break;
        };
        for line in rows.lines().rev() {
            if let Some(e) = serde_json::from_str(line).ok().and_then(|row| parse(&row)) {
                result.push(e);
                if result.len() == 100 {
                    break;
                }
            }
        }
        until = from;
        seconds *= 4;
    }
    result.reverse();
    Ok(result)
}
#[cfg(test)]
#[test]
fn kernel_time_and_message() {
    let event=parse(&serde_json::json!({"timestamp":"2026-12-30 02:00:01.000000+0000","messageType":"Error","eventMessage":"测试"})).unwrap();
    assert_eq!(event.time, "2026-12-30T02:00:01.000000Z");
    assert_eq!(event.message, "测试");
}
