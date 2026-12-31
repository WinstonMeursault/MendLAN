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
        .take(513)
        .collect())
}

fn parse(row: &Value) -> Option<Event> {
    let micros = row["__REALTIME_TIMESTAMP"].as_str()?.parse::<i128>().ok()?;
    let timestamp = OffsetDateTime::from_unix_timestamp_nanos(micros.checked_mul(1000)?).ok()?;
    Some(Event {
        record: row["__CURSOR"].as_str().unwrap_or_default().into(),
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
    limit: usize,
    level: Level,
) -> io::Result<Vec<Event>> {
    let end = end - time::Duration::nanoseconds(1);
    let rows = p.read(
        "/usr/bin/journalctl",
        &[
            "--system",
            "--no-pager",
            "--output=json",
            &format!("--lines={limit}"),
            match level {
                Level::Critical => "--priority=crit",
                Level::Error => "--priority=err",
                Level::Warning => "--priority=warning",
                Level::Info => "--priority=info",
                Level::All => "--priority=debug",
            },
            "--since",
            &format!("@{}.{:06}", start.unix_timestamp(), start.microsecond()),
            "--until",
            &format!("@{}.{:06}", end.unix_timestamp(), end.microsecond()),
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

pub(super) fn system_info(_: &Probe) -> io::Result<Value> {
    let boot = field(&fs::read_to_string("/proc/stat")?, "btime", ' ')
        .and_then(|v| v.parse().ok())
        .and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok());
    let fw = fs::read_to_string("/sys/class/dmi/id/bios_version").unwrap_or_default();
    Ok(
        json!({"build":version(&fs::read_to_string("/proc/sys/kernel/osrelease")?),"boot_utc":boot.map(utc),"firmware":version(&fw)}),
    )
}

pub(super) fn disk(_: &Probe, data: &mut Value) {
    let disks: Vec<_> = fs::read_dir("/sys/block")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let model = fs::read_to_string(path.join("device/model")).ok()?;
            let size = fs::read_to_string(path.join("size"))
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()?
                .checked_mul(512)?;
            Some(json!({"bytes":size,"model":super::super::hardware::product(&model)}))
        })
        .take(16)
        .collect();
    data["disks"] = json!(disks);
    for (index, disk) in data["disks"].as_array_mut().unwrap().iter_mut().enumerate() {
        disk["disk_id"] = json!(index + 1);
    }
    data["issues"] = json!(["smart_unsupported", "disk_links_unavailable"]);
}

pub(super) fn battery(_: &Probe) -> io::Result<Value> {
    let mut batteries = vec![];
    for entry in fs::read_dir("/sys/class/power_supply")? {
        let path = entry?.path();
        if fs::read_to_string(path.join("type"))
            .unwrap_or_default()
            .trim()
            != "Battery"
        {
            continue;
        }
        let n = |k: &str| {
            fs::read_to_string(path.join(k))
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()
        };
        batteries.push(
            json!({"battery_id":batteries.len()+1,"charge_percent":n("capacity"),"cycles":n("cycle_count"),
            "design_uwh":n("energy_full_design"),"full_uwh":n("energy_full"),
            "design_uah":n("charge_full_design"),"full_uah":n("charge_full")}),
        );
        if batteries.len() == 8 {
            break;
        }
    }
    if batteries.is_empty() {
        return Ok(Value::Null);
    }
    Ok(json!({"batteries":batteries}))
}

fn counters() -> io::Result<(u64, u64, Option<u64>)> {
    let stat = fs::read_to_string("/proc/stat")?;
    let ticks: Vec<u64> = stat
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|s| s.parse().ok())
        .collect();
    if ticks.len() < 5 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let disk = fs::read_to_string("/proc/diskstats").ok().and_then(|s| {
        let mut sectors = s
            .lines()
            .filter_map(|line| {
                let fields: Vec<_> = line.split_whitespace().collect();
                let name = *fields.get(2)?;
                if !["sd", "nvme", "vd", "mmcblk", "xvd"]
                    .iter()
                    .any(|p| name.starts_with(p))
                    || !std::path::Path::new("/sys/block").join(name).exists()
                {
                    return None;
                }
                fields
                    .get(5)?
                    .parse::<u64>()
                    .ok()?
                    .checked_add(fields.get(9)?.parse().ok()?)
            })
            .peekable();
        sectors.peek()?;
        sectors.sum::<u64>().checked_mul(512)
    });
    Ok((ticks.iter().sum(), ticks[3] + ticks[4], disk))
}

pub(super) fn performance(p: &Probe) -> io::Result<Value> {
    let start = Instant::now();
    let (t, i, b) = counters()?;
    for _ in 0..5 {
        if (p.cancelled)() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let (total, idle, bytes) = counters()?;
    let dt = total.saturating_sub(t);
    let cpu = (dt > 0).then(|| 100. * dt.saturating_sub(idle.saturating_sub(i)) as f64 / dt as f64);
    let rate = bytes
        .and_then(|v| v.checked_sub(b?))
        .map(|d| d as f64 / start.elapsed().as_secs_f64());
    let mem = fs::read_to_string("/proc/meminfo")?;
    let kb = |key| {
        field(&mem, key, ':')?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    };
    Ok(
        json!({"cpu_percent":cpu,"disk_bytes_per_second":rate,"total_memory_bytes":kb("MemTotal"),"available_memory_bytes":kb("MemAvailable")}),
    )
}
