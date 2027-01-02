use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Output},
};

fn run(rows: &[Value], format: &str, at: &str, minutes: &str) -> Output {
    let mut f = tempfile::NamedTempFile::new().unwrap();
    for row in rows {
        writeln!(f, "{row}").unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_mendlan"))
        .args([
            "incident",
            "--at",
            at,
            "--minutes",
            minutes,
            "--format",
            format,
            "--input",
        ])
        .arg(f.path())
        .output()
        .unwrap()
}
const AT: &str = "2026-01-01T08:15:00+08:00";
fn row(id: u8, kind: &str, data: Value) -> Value {
    json!({"id":id,"kind":kind,"result":data})
}
fn summary(rows: &[Value]) -> Value {
    let out = run(rows, "summary", AT, "15");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn aligned_window_and_redaction() {
    let rows = [
        row(
            1,
            "logs",
            json!({"query":{"messages":false,"channel":"system","from":"2026-01-01T00:00:00Z","to":"2026-01-01T00:30:00Z"},
            "has_more":true,"next_cursor":"SECRET","events":[
            {"time":"2026-01-01T00:30:00Z","source":"Disk","id":7},
            {"time":"2026-01-01T00:00:00Z","source":"Display","id":4101,"level":3},
            {"time":"2026-01-01T00:15:00.2Z","source":"SECRET","id":42}]}),
        ),
        row(
            2,
            "diagnose",
            json!({"findings":[],"timeline":[{"utc":"2026-01-01T00:15:00.05Z","source":"Kernel-Power","id":41}]}),
        ),
        row(
            3,
            "crash",
            json!({"topic":"crash","bugchecks":[{"time_utc":"2026-01-01T00:14:59Z","code":278}],"bugchecks_truncated":true}),
        ),
        row(
            4,
            "monitor",
            json!({"platform":"windows","start_utc":"2026-01-01T00:15:00Z","interval":2,"duration":4,"gpu_provider":"none",
            "samples":[{"offset_ms":100,"cost_ms":1,"cpu_percent":95.0},{"offset_ms":2000,"cost_ms":0,"issue":"missed_slot"}]}),
        ),
        row(
            5,
            "system",
            json!({"topic":"system","boot_utc":"2025-12-31T23:59:59Z"}),
        ),
    ];
    let r = summary(&rows);
    assert_eq!(r["at"], "2026-01-01T00:15:00Z");
    let events = r["timeline"].as_array().unwrap();
    assert_eq!(
        events
            .iter()
            .map(|v| v["task"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [1, 3, 2, 4, 1, 4]
    );
    assert_eq!(events[1]["code"], 278);
    assert_eq!(events[1]["stop_name"], "VIDEO_TDR_FAILURE");
    assert_eq!(events[1]["observed_count"], 1);
    assert_eq!(events[3]["sample"]["cpu_percent"], 95.0);
    assert_eq!(events[4]["source"], "other");
    assert_eq!(events[5]["sample"]["issue"], "missed_slot");
    assert!(r["coverage"][0]["limited"] == true && r["coverage"][2]["limited"] == true);
    assert!(!r.to_string().contains("SECRET"));
    let out = run(&rows, "markdown", AT, "15");
    assert!(out.status.success());
    let md = String::from_utf8(out.stdout).unwrap();
    for s in [
        "Display",
        "4101",
        "0x00000116",
        "Kernel-Power",
        "95",
        "不能证明因果",
    ] {
        assert!(md.contains(s), "{s}");
    }
    assert!(!md.contains("SECRET"));
}

#[test]
fn rejects_invalid_windows_and_sensitive_input() {
    let data = [row(
        1,
        "logs",
        json!({"query":{"messages":false},"events":[]}),
    )];
    for (at, m) in [
        (AT, "0"),
        (AT, "1441"),
        ("2026-01-01T12:00:00", "5"),
        ("1970-01-01T00:00:00Z", "1"),
    ] {
        assert!(!run(&data, "summary", at, m).status.success());
    }
    let out = run(
        &[row(
            1,
            "logs",
            json!({"query":{"messages":true},"events":[{"message":"SECRET"}]}),
        )],
        "summary",
        AT,
        "15",
    );
    assert!(
        !out.status.success()
            && out.stdout.is_empty()
            && !String::from_utf8_lossy(&out.stderr).contains("SECRET")
    );
    let empty = summary(&data);
    assert_eq!(empty["timeline"], json!([]));
    assert_eq!(empty["coverage"][0]["limited"], true);
}

#[test]
fn cap_prefers_nearest_evidence_and_preserves_gaps() {
    let rows:Vec<_>=(1..=4).map(|i|row(i,"logs",json!({"query":{"messages":false},
        "events":(0..40).map(|j|json!({"time":format!("2026-01-01T00:14:{j:02}Z"),"id":j,"source":"Display"})).collect::<Vec<_>>()}))).collect();
    let r = summary(&rows);
    assert_eq!(r["truncated"], true);
    assert_eq!(r["timeline"].as_array().unwrap().len(), 64);
    assert_eq!(r["timeline"][63]["id"], 39);
}

#[test]
fn offline_findings_and_partial_tasks_keep_provenance() {
    let mut denied = row(1, "logs", Value::Null);
    denied["event"] = json!("failed");
    denied["reason"] = json!("access_denied");
    let mut diag = row(
        2,
        "diagnose",
        json!({"findings":[{"source":"WHEA-Logger","id":18,"count":40,"latest_utc":"2026-01-01T00:14:59Z"}]}),
    );
    for r in [&mut denied, &mut diag] {
        r["session"] = json!("a".repeat(32));
        r["recorded_utc"] = json!("2026-01-02T00:00:00Z");
    }
    diag["event"] = json!("completed");
    let r = summary(&[denied, diag]);
    assert_eq!(r["coverage"][0]["issues"][0], "access_denied");
    assert_eq!(r["observations"], 1);
    let item = &r["timeline"][0];
    assert_eq!(item["latest_only"], true);
    assert_eq!(item["category"], "hardware");
    assert_eq!(item["offset_ms"], -1000);
    assert_eq!(item["task"], 2);
}

#[test]
fn crash_files_are_independent_of_events_and_use_only_validated_metadata() {
    let rows = [row(
        1,
        "crash",
        json!({"topic":"crash","bugchecks":[],
        "crash_files":[{"time_utc":AT,"file_type":"minidump","untrusted":"SECRET"},
        {"time_utc":"2026-01-01T00:16:00Z","file_type":"memory_dump"},
        {"time_utc":"2026-01-01T00:30:00Z","file_type":"panic"}],
        "issues":["crash_files_limit"],"latest_modified_utc":AT}),
    )];
    let result = summary(&rows);
    assert_eq!(result["observations"], 2);
    assert_eq!(result["timeline"][0]["category"], "crash_file");
    assert_eq!(result["timeline"][1]["file_type"], "memory_dump");
    assert_eq!(result["coverage"][0]["issues"][0], "crash_files_limit");
    assert!(!result.to_string().contains("SECRET"));
    let mut sensitive = rows;
    sensitive[0]["result"]["crash_files"][0]["path"] = json!("SECRET");
    assert!(!run(&sensitive, "summary", AT, "15").status.success());
    let legacy = summary(&[row(
        1,
        "crash",
        json!({"topic":"crash","latest_modified_utc":AT}),
    )]);
    assert_eq!(legacy["timeline"][0]["latest_only"], true);
}
