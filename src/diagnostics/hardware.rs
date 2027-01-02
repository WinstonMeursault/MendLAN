//! Only product families and versions from dedicated inventory fields are eligible.
use super::{Driver, System};
use serde::Serialize;

pub(super) fn version(s: &str) -> Option<&str> {
    let s = s.trim();
    (s.len() <= 40
        && s.bytes().any(|b| b.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)))
    .then_some(s)
}

pub(super) fn driver_version(s: &str) -> Option<&str> {
    let v = s.trim();
    ((2..=4).contains(&v.split('.').count())
        && v.split('.')
            .all(|part| (1..=5).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
        && v.parse::<std::net::Ipv4Addr>().is_err())
    .then_some(v)
}

pub(super) fn date(s: &str) -> Option<&str> {
    use time::{OffsetDateTime, format_description::well_known::Rfc3339};
    (s.len() == 10 && OffsetDateTime::parse(&format!("{s}T00:00:00Z"), &Rfc3339).is_ok())
        .then_some(s)
}

pub(super) fn product(s: &str) -> Option<&str> {
    let s = s.trim();
    let vendor = [
        "Intel ",
        "12th Gen Intel",
        "13th Gen Intel",
        "11th Gen Intel",
        "14th Gen Intel",
        "Neoverse",
        "aarch64 implementer ",
        "QEMU ",
        "Ampere ",
        "Intel(",
        "AMD ",
        "Advanced Micro Devices ",
        "NVIDIA ",
        "Apple ",
        "Qualcomm ",
        "ARM ",
        "Microsoft Basic Display",
        "Radeon ",
        "GeForce ",
        "VirtualBox ",
        "VMware ",
        "Red Hat ",
        "Virtio ",
        "Realtek ",
        "MediaTek ",
        "Broadcom ",
        "Samsung ",
        "Kingston ",
        "SK hynix ",
        "WD ",
        "WDC ",
        "Crucial ",
        "SanDisk ",
    ];
    (s.len() <= 112
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" ()-.,+".contains(&b))
        && vendor
            .iter()
            .any(|v| s.get(..v.len()).is_some_and(|a| a.eq_ignore_ascii_case(v)))
        && !s.contains(".."))
    .then_some(s)
}

#[derive(Serialize)]
pub(super) struct Hardware<'a> {
    pub build: Option<&'a str>,
    pub os_version: Option<&'a str>,
    pub memory_bytes: Option<u64>,
    pub cpu: Vec<&'a str>,
    pub gpu: Vec<&'a str>,
    pub drivers: Vec<Driver>,
}

impl<'a> Hardware<'a> {
    pub fn new(system: Option<&'a System>, drivers: &[Driver]) -> Self {
        let models = |items: &'a [Option<String>]| {
            items
                .iter()
                .flatten()
                .filter_map(|s| {
                    let s = s.rsplit("controller: ").next()?;
                    let s = s.split(" @ ").next()?;
                    product(s)
                })
                .take(4)
                .collect::<Vec<_>>()
        };
        let cpu = system.map(|s| models(&s.cpu)).unwrap_or_default();
        let gpu = system.map(|s| models(&s.gpu)).unwrap_or_default();
        let mut drivers: Vec<_> = drivers
            .iter()
            .filter_map(|d| {
                let name = match d.name.as_str() {
                    "nvidia" | "amdgpu" | "i915" | "xe" | "nouveau" | "nvme" | "iwlwifi" => {
                        d.name.as_str()
                    }
                    _ => product(&d.name)?,
                };
                Some(Driver {
                    name: name.into(),
                    version: Some(version(d.version.as_deref()?)?.into()),
                })
            })
            .collect();
        drivers.sort_by_key(|d| !gpu.contains(&d.name.as_str()));
        drivers.dedup_by(|a, b| a.name == b.name && a.version == b.version);
        drivers.truncate(24);
        Self {
            build: system.and_then(|s| version(&s.build)),
            os_version: system.and_then(|s| {
                s.os.split_whitespace()
                    .find(|v| v.starts_with(|c: char| c.is_ascii_digit()))
                    .and_then(version)
            }),
            memory_bytes: system.and_then(|s| s.memory_bytes),
            cpu,
            gpu,
            drivers,
        }
    }
}
