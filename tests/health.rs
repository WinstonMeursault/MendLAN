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
