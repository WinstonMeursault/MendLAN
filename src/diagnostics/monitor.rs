//! A fixed number of slots on a monotonic clock. No catch-up bursts or zero filling.
use super::capture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io,
    process::Command,
    time::{Duration, Instant},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Clone, Copy, Debug, clap::Parser, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// Seconds per sample (2-60)
    #[arg(long, default_value_t = 2)]
    pub interval: u16,
    /// Seconds in total (multiple of interval, 1-60 samples)
    #[arg(long, default_value_t = 120)]
    pub duration: u16,
}

#[derive(Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub offset_ms: u32,
    pub cost_ms: u32,
    pub cpu_percent: Option<f64>,
    pub memory_used_bytes: Option<u64>,
    pub disk_mb_per_second: Option<f64>,
    pub gpu_percent: Option<f64>,
    pub vram_used_bytes: Option<u64>,
    pub gpu_temp_c: Option<f64>,
    pub gpu_power_w: Option<f64>,
    pub issue: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    pub platform: String,
    pub start_utc: String,
    pub interval: u16,
    pub duration: u16,
    pub gpu_provider: String,
    pub samples: Vec<Sample>,
}

impl Plan {
    pub fn valid(self) -> bool {
        (2..=60).contains(&self.interval)
            && self.duration > 0
            && self.duration.is_multiple_of(self.interval)
            && self.duration / self.interval <= 60
    }

    pub fn run(self, cancel: &dyn Fn() -> bool) -> io::Result<Value> {
        if !self.valid() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "interval must be 2-60 seconds and duration must span 1-60 whole intervals",
            ));
        }
        let gpu = Gpu::detect();
        let start = Instant::now();
        let mut series = Series {
            platform: std::env::consts::OS.into(),
            start_utc: OffsetDateTime::now_utc()
                .format(&Rfc3339)
                .map_err(io::Error::other)?,
            interval: self.interval,
            duration: self.duration,
            gpu_provider: gpu.name().into(),
            samples: vec![],
        };
        let step = Duration::from_secs(self.interval.into());
        for i in 0..self.duration / self.interval {
            if cancel() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let deadline = start + step * u32::from(i + 1);
            let now = Instant::now();
            let mut row = Sample {
                offset_ms: now.duration_since(start).as_millis() as u32,
                ..Default::default()
            };
            if now >= deadline {
                row.offset_ms = u32::from(i) * u32::from(self.interval) * 1000;
                row.issue = Some("missed_slot".into());
            } else {
                let stop = || cancel() || Instant::now() >= deadline;
                if let Err(e) = base(&mut row, deadline, &stop) {
                    row.issue = Some(
                        if stop() {
                            "timeout"
                        } else {
                            super::inspect::reason(&e)
                        }
                        .into(),
                    );
                }
                if !stop() {
                    gpu.read(
                        &mut row,
                        deadline.min(Instant::now() + Duration::from_millis(500)),
                        &stop,
                    );
                }
                row.cost_ms = now.elapsed().as_millis() as u32;
            }
            series.samples.push(row);
            loop {
                if cancel() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(left.min(Duration::from_millis(50)));
            }
        }
        series.checked()
    }
}

impl Series {
    pub fn checked(self) -> io::Result<Value> {
        let plan = Plan {
            interval: self.interval,
            duration: self.duration,
        };
        let width = u32::from(self.interval) * 1000;
        if !plan.valid()
            || self.samples.len() != usize::from(self.duration / self.interval)
            || !matches!(self.platform.as_str(), "windows" | "macos" | "linux")
            || !matches!(
                self.gpu_provider.as_str(),
                "none" | "ioreg" | "amdgpu" | "nvidia-smi"
            )
            || OffsetDateTime::parse(&self.start_utc, &Rfc3339).is_err()
            || self.samples.iter().enumerate().any(|(i, s)| {
                s.offset_ms / width != i as u32
                    || [s.cpu_percent, s.gpu_percent]
                        .into_iter()
                        .flatten()
                        .any(|p| !(0.0..=100.0).contains(&p))
                    || s.disk_mb_per_second.is_some_and(|v| v < 0.0)
                    || s.gpu_power_w.is_some_and(|v| v < 0.0)
                    || s.issue.as_deref().is_some_and(|issue| {
                        issue != "missed_slot" && super::report::safe_reason(issue) == "other_limit"
                    })
            })
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if serde_json::to_vec(&self)?.len() > 20 * 1024 {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        Ok(serde_json::to_value(self)?)
    }
}

pub fn checked(data: &Value) -> io::Result<Value> {
    serde_json::from_value::<Series>(data.clone())
        .map_err(|_| io::ErrorKind::InvalidData)?
        .checked()
}

#[cfg(not(target_os = "macos"))]
fn base(s: &mut Sample, deadline: Instant, stop: &dyn Fn() -> bool) -> io::Result<()> {
    // The sampling loop already reads the GPU once per slot.
    use super::inspect::Topic;
    #[cfg(windows)]
    let v = super::inspect::windows(Topic::Performance, true, deadline, stop)?;
    #[cfg(target_os = "linux")]
    let v = super::unix::inspect(Topic::Performance, deadline, stop)?;
    s.cpu_percent = v["cpu_percent"]
        .as_f64()
        .filter(|n| (0.0..=100.0).contains(n))
        .map(|n| (n * 100.0).round() / 100.0);
    s.memory_used_bytes = v["total_memory_bytes"]
        .as_u64()
        .and_then(|total| total.checked_sub(v["available_memory_bytes"].as_u64()?));
    s.disk_mb_per_second = v["disk_bytes_per_second"]
        .as_f64()
        .map(|n| (n / 1000.).round() / 1000.);
    Ok(())
}

#[cfg(target_os = "macos")]
fn base(s: &mut Sample, deadline: Instant, stop: &dyn Fn() -> bool) -> io::Result<()> {
    let read = |program: &str, args: &[&str]| {
        capture(
            Command::new(program).args(args).env("LC_ALL", "C"),
            deadline,
            stop,
        )
        .map(|b| String::from_utf8_lossy(&b).into_owned())
    };
    if let (Ok(mem), Ok(vm)) = (
        read("/usr/sbin/sysctl", &["-n", "hw.memsize"]),
        read("/usr/bin/vm_stat", &[]),
    ) {
        s.memory_used_bytes = (|| {
            let page = vm
                .split_once("page size of ")?
                .1
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()?;
            let free = vm
                .lines()
                .find_map(|l| l.strip_prefix("Pages free:"))?
                .trim()
                .trim_end_matches('.')
                .parse::<u64>()
                .ok()?;
            mem.trim()
                .parse::<u64>()
                .ok()?
                .checked_sub(page.checked_mul(free)?)
        })();
    }
    let text = read("/usr/sbin/iostat", &["-n", "1", "-c", "2", "-w", "1"])?;
    let fields: Vec<_> = text
        .lines()
        .next_back()
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    if fields.len() == 9 {
        s.disk_mb_per_second = fields[2].parse().ok();
        s.cpu_percent = fields[5]
            .parse::<u8>()
            .ok()
            .and_then(|v| 100u8.checked_sub(v))
            .map(f64::from);
    }
    Ok(())
}

pub(super) fn gpu_snapshot(data: &mut Value, deadline: Instant, stop: &dyn Fn() -> bool) {
    let gpu = Gpu::detect();
    let mut sample = Sample::default();
    gpu.read(&mut sample, deadline, stop);
    data["gpu_provider"] = serde_json::json!(gpu.name());
    data["gpu_percent"] = serde_json::json!(sample.gpu_percent);
    data["vram_used_bytes"] = serde_json::json!(sample.vram_used_bytes);
    data["gpu_temp_c"] =
        serde_json::json!(sample.gpu_temp_c.filter(|v| (-50.0..=150.0).contains(v)));
    data["gpu_power_w"] = serde_json::json!(sample.gpu_power_w);
}

enum Gpu {
    #[cfg(target_os = "macos")]
    Apple,
    #[cfg(not(target_os = "macos"))]
    Nvidia(std::path::PathBuf),
    #[cfg(target_os = "linux")]
    Amd(std::path::PathBuf),
    #[cfg(not(target_os = "macos"))]
    None,
}

impl Gpu {
    fn detect() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::Apple
        }
        #[cfg(not(target_os = "macos"))]
        {
            #[cfg(windows)]
            let path = std::env::var_os("SystemRoot")
                .map(std::path::PathBuf::from)
                .map(|root| {
                    let dir = if cfg!(target_arch = "x86")
                        && std::env::var_os("PROCESSOR_ARCHITEW6432").is_some()
                    {
                        "Sysnative"
                    } else {
                        "System32"
                    };
                    root.join(dir).join("nvidia-smi.exe")
                });
            #[cfg(target_os = "linux")]
            let path = Some(std::path::PathBuf::from("/usr/bin/nvidia-smi"));
            if let Some(path) = path.filter(|p| p.is_absolute() && p.is_file()) {
                return Self::Nvidia(path);
            }
            #[cfg(target_os = "linux")]
            for n in 0..16 {
                let dir = std::path::PathBuf::from(format!("/sys/class/drm/card{n}/device"));
                if dir.join("gpu_busy_percent").is_file()
                    && std::fs::read_link(dir.join("driver")).is_ok_and(|d| d.ends_with("amdgpu"))
                {
                    return Self::Amd(dir);
                }
            }
            Self::None
        }
    }
    fn name(&self) -> &'static str {
        match self {
            #[cfg(target_os = "macos")]
            Self::Apple => "ioreg",
            #[cfg(not(target_os = "macos"))]
            Self::Nvidia(_) => "nvidia-smi",
            #[cfg(target_os = "linux")]
            Self::Amd(_) => "amdgpu",
            #[cfg(not(target_os = "macos"))]
            Self::None => "none",
        }
    }
    fn read(&self, s: &mut Sample, deadline: Instant, stop: &dyn Fn() -> bool) {
        match self {
            #[cfg(target_os = "macos")]
            Self::Apple => {
                let Ok(bytes) = capture(
                    Command::new("/usr/sbin/ioreg").args(["-r", "-c", "IOAccelerator", "-w0"]),
                    deadline,
                    stop,
                ) else {
                    return;
                };
                s.gpu_percent = String::from_utf8_lossy(&bytes)
                    .lines()
                    .filter(|l| l.contains("\"PerformanceStatistics\""))
                    .find_map(|l| {
                        l.split_once("\"Device Utilization %\"=")?
                            .1
                            .split(|c: char| !c.is_ascii_digit())
                            .next()?
                            .parse()
                            .ok()
                    });
            }
            #[cfg(not(target_os = "macos"))]
            Self::Nvidia(path) => {
                let Ok(bytes) = capture(
                    Command::new(path)
                        .args([
                            "--id=0",
                            "--query-gpu=utilization.gpu,memory.used,temperature.gpu,power.draw",
                            "--format=csv,noheader,nounits",
                        ])
                        .env("LC_ALL", "C"),
                    deadline,
                    stop,
                ) else {
                    return;
                };
                nvidia(s, &String::from_utf8_lossy(&bytes));
            }
            #[cfg(target_os = "linux")]
            Self::Amd(dir) => {
                let read = |p: std::path::PathBuf| {
                    std::fs::read_to_string(p).ok()?.trim().parse::<i64>().ok()
                };
                s.gpu_percent = read(dir.join("gpu_busy_percent")).map(|v| v as f64);
                s.vram_used_bytes =
                    read(dir.join("mem_info_vram_used")).and_then(|n| n.try_into().ok());
                if let Some(hw) = std::fs::read_dir(dir.join("hwmon"))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .next()
                {
                    s.gpu_temp_c = read(hw.path().join("temp1_input")).map(|v| v as f64 / 1000.);
                    s.gpu_power_w = read(hw.path().join("power1_average")).map(|v| v as f64 / 1e6);
                }
            }
            #[cfg(not(target_os = "macos"))]
            Self::None => (),
        }
        s.gpu_percent = s.gpu_percent.filter(|n| (0.0..=100.0).contains(n));
        s.gpu_power_w = s.gpu_power_w.filter(|n| n.is_finite() && *n >= 0.);
    }
}

#[cfg(any(not(target_os = "macos"), test))]
fn nvidia(s: &mut Sample, text: &str) {
    let mut columns = text.trim().split(',').map(str::trim);
    s.gpu_percent = columns.next().and_then(|v| v.parse().ok());
    s.vram_used_bytes = columns
        .next()
        .and_then(|v| v.parse::<u64>().ok()?.checked_mul(1024 * 1024));
    s.gpu_temp_c = columns.next().and_then(|v| v.parse().ok());
    s.gpu_power_w = columns.next().and_then(|v| v.parse().ok());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits_and_cancellation() {
        for (interval, duration) in [(0, 10), (1, 2), (61, 61), (2, 0), (2, 122), (2, 3)] {
            assert!(!Plan { interval, duration }.valid());
        }
        for (interval, duration) in [(2, 120), (60, 3600), (3, 3)] {
            let p = Plan { interval, duration };
            assert!(p.valid());
            assert_eq!(
                p.run(&|| true).unwrap_err().kind(),
                io::ErrorKind::Interrupted
            );
        }
    }
    #[test]
    fn gpu_units_and_missing_readings() {
        let mut s = Sample::default();
        nvidia(&mut s, "89, 4096, 71, 103.42\r\n");
        assert_eq!(s.vram_used_bytes, Some(4294967296));
        assert_eq!(s.gpu_power_w, Some(103.42));
        nvidia(&mut s, "0, [N/A], 0, N/A");
        assert_eq!(s.gpu_percent, Some(0.0));
        assert_eq!(s.vram_used_bytes, None);
        assert_eq!(s.gpu_power_w, None);
    }
}
