use serde_json::{Value, json};
use std::io::Write;
use std::process::Command;

fn report(topic: &str, mut result: Value) -> Value {
    result["topic"] = json!(topic);
    let mut input = tempfile::NamedTempFile::new().unwrap();
    writeln!(input, "{}", json!({"kind":topic,"id":1,"result":result})).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mendlan"))
        .arg("report")
        .arg(input.path())
        .args(["--format", "summary"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("PRIVATE"));
    let parsed: Value = serde_json::from_str(&text).unwrap();
    parsed["records"][0].clone()
}

#[test]
fn storage_health_keeps_zero_unknown_and_per_disk_warnings_distinct() {
    let r = report(
        "disk",
        json!({"disks":[
        {"disk_id":2,"nvme":true,"wear_percent":0,"power_on_hours":154,"temperature_c":39,"media_errors":0,"unsafe_shutdowns":7,"device_label":"PRIVATE"},
        {"disk_id":1,"wear_percent":101,"read_errors_uncorrected":2,"write_errors_uncorrected":0,"power_on_hours":-1,"temperature_c":65535},
        {"wear_percent":"PRIVATE","temperature_c":null,"media_errors":-1}
    ],"issues":["reliability_partial"]}),
    );
    let disks = &r["data"]["disks"];
    assert_eq!(disks[0]["wear_percent"], 0);
    assert_eq!(disks[0]["unsafe_shutdowns"], 7);
    assert_eq!(disks[0]["temperature_c"], 39);
    assert_eq!(disks[0]["nvme"], true);
    assert_eq!(disks[1]["wear_percent"], 101);
    assert_eq!(disks[1]["write_errors_uncorrected"], 0);
    assert!(disks[1]["power_on_hours"].is_null() && disks[1]["temperature_c"].is_null());
    assert!(disks[2]["media_errors"].is_null());
    assert_eq!(r["data"]["issues"][0], "reliability_partial");
    assert!(!r["guidance"].as_array().unwrap().is_empty());
    let clean = report(
        "disk",
        json!({"disks":[{"wear_percent":0,"media_errors":0,"unsafe_shutdowns":1}]}),
    );
    assert!(clean["guidance"].as_array().unwrap().is_empty());
}

#[test]
fn hardware_reports_retain_specs_without_module_or_adapter_identifiers() {
    let r = report(
        "hardware",
        json!({"memory_slots":4,"memory_modules_installed":2,
        "memory_modules":[{"bytes":8589934592u64,"speed":5600,"smbios_type":34,"form_factor":12,"locator":"PRIVATE"},{"speed":0,"smbios_type":-1}],
        "logical_processors":16,"physical_cores":8,"gpu_driver_versions":["32.0.15.7283","PRIVATE123","192.168.1.1"],
        "gpu":[{"model":"NVIDIA GeForce RTX 5080","version":"PRIVATE"}]}),
    );
    let d = &r["data"];
    assert_eq!(d["memory_slots"], 4);
    assert_eq!(d["memory_modules_installed"], 2);
    assert_eq!(d["memory_modules"][0]["speed"], 5600);
    assert_eq!(d["memory_modules"][0]["smbios_type"], 34);
    assert!(d["memory_modules"][1]["speed"].is_null());
    assert_eq!(d["physical_cores"], 8);
    assert_eq!(d["logical_processors"], 16);
    assert_eq!(d["gpu_driver_versions"], json!(["32.0.15.7283"]));
    assert_eq!(d["gpu"][0], "NVIDIA GeForce RTX 5080");
    let s = report("system", json!({"firmware_date":"2025-12-31","uefi":true}));
    assert_eq!(s["data"]["firmware_date"], "2025-12-31");
    assert_eq!(s["data"]["uefi"], true);
    assert!(
        report("system", json!({"firmware_date":"2025-02-30"}))["data"]["firmware_date"].is_null()
    );
}

#[test]
fn battery_health_is_recomputed_per_pack_with_matching_units() {
    let r = report(
        "battery",
        json!({"batteries":[
            {"battery_id":1,"design_mwh":50000,"full_mwh":40000,"health_percent":99,"battery_power_mw":-12345,"voltage_mv":12400,"external_power":false},
            {"battery_id":2,"design_uah":3000,"full_uwh":2500,"health_percent":42,"battery_power_mw":4294967295u64},
            {"battery_id":3,"design_mah":4000,"full_mah":4040,"battery_power_mw":0},
            {"battery_id":4,"design_mwh":0,"full_mwh":33000}
        ]}),
    );
    let b = &r["data"]["batteries"];
    assert_eq!(b[0]["health_percent"], 80.0);
    assert_eq!(b[0]["battery_power_mw"], -12345);
    assert_eq!(b[0]["external_power"], false);
    assert!(b[1]["health_percent"].is_null() && b[1]["battery_power_mw"].is_null());
    assert_eq!(b[2]["health_percent"], 101.0);
    assert_eq!(b[2]["battery_power_mw"], 0);
    assert!(b[3]["health_percent"].is_null());
}

#[test]
fn sensor_units_and_limits_survive_redaction() {
    let r = report(
        "performance",
        json!({"cpu_frequency_mhz":3200,"cpu_temp_c":70.5,
    "fan_rpm":[2200,0,-1,999999,"PRIVATE"],"gpu_provider":"nvidia-smi","gpu_percent":0,
    "gpu_temp_c":67,"gpu_power_w":120.5,"vram_used_bytes":1024}),
    );
    let d = &r["data"];
    assert_eq!(d["fan_rpm"], json!([2200, 0]));
    assert_eq!(d["cpu_frequency_mhz"], 3200);
    assert_eq!(d["cpu_temp_c"], 70.5);
    assert_eq!(d["gpu_power_w"], 120.5);
    assert_eq!(d["gpu_percent"], 0);
    assert_eq!(d["vram_used_bytes"], 1024);
    assert_eq!(d["gpu_provider"], "nvidia-smi");
    let r = report(
        "performance",
        json!({"gpu_provider":"PRIVATE","gpu_percent":120,"cpu_temp_c":-273,"cpu_frequency_mhz":0,"gpu_power_w":-1}),
    );
    for k in [
        "gpu_provider",
        "gpu_percent",
        "cpu_temp_c",
        "cpu_frequency_mhz",
        "gpu_power_w",
    ] {
        assert!(r["data"][k].is_null());
    }
}
