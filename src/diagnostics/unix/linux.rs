use super::*;
use std::fs;

fn field(data: &str, name: &str, delimiter: char) -> Option<String> {
    data.lines()
        .filter_map(|line| line.split_once(delimiter))
        .find(|(k, _)| k.trim() == name)
        .map(|(_, v)| v.trim().trim_matches('"').into())
}

fn cpu_name(cpu: &str) -> String {
    // ARM systems often expose the implementer and part instead of model name.
    field(cpu, "model name", ':')
        .or_else(|| field(cpu, "Processor", ':'))
        .or_else(|| {
            Some(format!(
                "{} implementer {} part {}",
                std::env::consts::ARCH,
                field(cpu, "CPU implementer", ':')?,
                field(cpu, "CPU part", ':')?
            ))
        })
        .unwrap_or_else(|| std::env::consts::ARCH.into())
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
            .or_else(|_| fs::read_to_string("/sys/firmware/devicetree/base/model"))
            .ok()
            .map(|s| s.trim_end_matches('\0').trim().into()),
        memory_bytes: field(&memory, "MemTotal", ':').and_then(|v| {
            v.split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()?
                .checked_mul(1024)
        }),
        cpu: vec![Some(cpu_name(&cpu))],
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

#[cfg(test)]
#[test]
fn cpu_identity_uses_only_model_fields() {
    assert_eq!(
        cpu_name("model name : Test CPU\nSerial : private"),
        "Test CPU"
    );
    let arm = cpu_name("processor : 0\nCPU implementer : 0x41\nCPU part : 0xd0c\nSerial : private");
    assert!(arm.ends_with("implementer 0x41 part 0xd0c"));
    assert_eq!(cpu_name("processor : 0"), std::env::consts::ARCH);
}
