use super::*;
use std::fs;

fn field(data: &str, name: &str, delimiter: char) -> Option<String> {
    data.lines()
        .filter_map(|line| line.split_once(delimiter))
        .find(|(k, _)| k.trim() == name)
        .map(|(_, v)| v.trim().trim_matches('"').into())
}

pub(super) fn system(p: &Probe) -> io::Result<System> {
    let os = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let cpu = fs::read_to_string("/proc/cpuinfo")?;
    let memory = fs::read_to_string("/proc/meminfo")?;
    let pci = p.read("/usr/bin/lspci", &[]).unwrap_or_default();
    Ok(System {
        os: field(&os, "PRETTY_NAME", '=').unwrap_or_else(|| "Linux".into()),
        build: fs::read_to_string("/proc/sys/kernel/osrelease")?
            .trim()
            .into(),
        model: fs::read_to_string("/sys/class/dmi/id/product_name")
            .ok()
            .map(|s| s.trim().into()),
        memory_bytes: field(&memory, "MemTotal", ':').and_then(|v| {
            v.split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()?
                .checked_mul(1024)
        }),
        cpu: vec![Some(
            field(&cpu, "model name", ':').unwrap_or_else(|| std::env::consts::ARCH.into()),
        )],
        gpu: pci
            .lines()
            .filter(|s| {
                s.contains("VGA compatible controller")
                    || s.contains("3D controller")
                    || s.contains("Display controller")
            })
            .map(|s| Some(s.into()))
            .collect(),
    })
}

pub(super) fn drivers(_: &Probe) -> io::Result<Vec<Driver>> {
    Ok(fs::read_to_string("/proc/modules")?
        .lines()
        .filter_map(|line| {
            let name = line.split_whitespace().next()?;
            let version = fs::read_to_string(format!("/sys/module/{name}/version"))
                .ok()
                .map(|s| s.trim().into());
            Some(Driver {
                name: name.into(),
                version,
            })
        })
        .take(512)
        .collect())
}

fn parse(row: &Value) -> Option<Event> {
    let micros = row["__REALTIME_TIMESTAMP"].as_str()?.parse::<i128>().ok()?;
    let timestamp = OffsetDateTime::from_unix_timestamp_nanos(micros.checked_mul(1000)?).ok()?;
    Some(Event {
        time: utc(timestamp),
        source: format!("kernel/priority-{}", row["PRIORITY"].as_str()?),
        id: 0,
        message: row["MESSAGE"].as_str()?.chars().take(1024).collect(),
    })
}

pub(super) fn events(
    p: &Probe,
    start: OffsetDateTime,
    end: OffsetDateTime,
    issues: &mut Vec<String>,
) -> io::Result<Vec<Event>> {
    let rows = p.read(
        "/usr/bin/journalctl",
        &[
            "--system",
            "--no-pager",
            "--output=json",
            "--lines=100",
            "--priority=warning",
            "--since",
            &format!("@{}", start.unix_timestamp()),
            "--until",
            &format!("@{}", end.unix_timestamp()),
            "_TRANSPORT=kernel",
        ],
    )?;
    let events: Vec<_> = rows
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok().and_then(|row| parse(&row)))
        .collect();
    if events.is_empty() {
        issues.push("no_visible_kernel_events".into());
    } else if events.len() != rows.lines().count() {
        issues.push("events_partial".into());
    }
    Ok(events)
}

#[cfg(test)]
#[test]
fn journal_time_and_message() {
    let event = parse(
        &serde_json::json!({"__REALTIME_TIMESTAMP":"1000000","PRIORITY":"3","MESSAGE":"测试"}),
    )
    .unwrap();
    assert_eq!(event.time, "1970-01-01T00:00:01Z");
    assert_eq!(event.message, "测试");
}
