use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SENTINEL_SECRET: &str = "private-secret";
const SENTINEL_URL: &str = "https://evil.example/leak";
const SENTINEL_LINK: &str = "[click](https://evil.example)";
const SENTINEL_ANSI: &str = "\u{1b}[31mRED\u{1b}[0m";

const BUNDLE_KINDS: [&str; 9] = [
    "system",
    "hardware",
    "disk",
    "battery",
    "performance",
    "drivers",
    "crash",
    "network",
    "diagnose",
];

const ALL_TOPICS: [&str; 10] = [
    "system",
    "hardware",
    "drivers",
    "disk",
    "battery",
    "performance",
    "crash",
    "network",
    "diagnose",
    "monitor",
];

fn diff_cmd(before: &Path, after: &Path, format: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mendlan"));
    cmd.arg("diff").arg(before).arg(after);
    if let Some(fmt) = format {
        cmd.args(["--format", fmt]);
    }
    cmd.output().unwrap()
}

fn diff_summary(before: &Path, after: &Path) -> Value {
    let out = diff_cmd(before, after, Some("summary"));
    assert!(
        out.status.success(),
        "diff summary 预期成功，stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());
    serde_json::from_slice(&out.stdout).unwrap()
}

fn write_jsonl(dir: &Path, name: &str, rows: &[Value]) -> PathBuf {
    let path = dir.path_or_self(name);
    let mut file = fs::File::create(&path).unwrap();
    for row in rows {
        writeln!(file, "{}", row).unwrap();
    }
    path
}

trait PathExt {
    fn path_or_self(&self, name: &str) -> PathBuf;
}

impl PathExt for Path {
    fn path_or_self(&self, name: &str) -> PathBuf {
        self.join(name)
    }
}

fn default_bundle_results(platform: &str) -> BTreeMap<&'static str, Value> {
    let mut map = BTreeMap::new();
    map.insert(
        "system",
        json!({
            "topic": "system",
            "platform": platform,
            "boot_utc": "2026-12-30T08:00:00Z",
            "version": "10.0.26100",
            "build": "26100",
            "firmware": "F.12",
            "issues": []
        }),
    );
    map.insert(
        "hardware",
        json!({
            "topic": "hardware",
            "platform": platform,
            "memory_bytes": 17_179_869_184u64,
            "os_version": "24H2",
            "cpu": ["Intel(R) Core(TM) i7-12700H"],
            "gpu": ["NVIDIA GeForce RTX 4060"],
            "issues": []
        }),
    );
    map.insert(
        "disk",
        json!({
            "topic": "disk",
            "platform": platform,
            "volumes": [
                {"volume_id": 1, "system": true, "bytes": 500_000_000_000u64, "free_bytes": 100_000_000_000u64}
            ],
            "disks": [
                {"disk_id": 0, "health": "Healthy"}
            ],
            "smart_predict_failure": [false],
            "issues": []
        }),
    );
    map.insert(
        "battery",
        json!({
            "topic": "battery",
            "platform": platform,
            "batteries": [
                {"battery_id": 0, "design_mwh": 50000, "full_mwh": 45000, "cycles": 100}
            ],
            "issues": []
        }),
    );
    map.insert(
        "performance",
        json!({
            "topic": "performance",
            "platform": platform,
            "cpu_percent": 15.5,
            "total_memory_bytes": 17_179_869_184u64,
            "available_memory_bytes": 8_589_934_592u64,
            "used_memory_bytes_approx": 8_589_934_592u64,
            "disk_bytes_per_second": 1024.0,
            "issues": []
        }),
    );
    map.insert(
        "drivers",
        json!({
            "topic": "drivers",
            "platform": platform,
            "problem_count": 0,
            "loaded_count": 120,
            "problems": [],
            "issues": []
        }),
    );
    map.insert(
        "crash",
        json!({
            "topic": "crash",
            "platform": platform,
            "bugchecks": [],
            "minidump_count": 0,
            "memory_dump_present": false,
            "issues": []
        }),
    );
    map.insert(
        "network",
        json!({
            "topic": "network",
            "platform": platform,
            "gateway_configured": true,
            "dns_configured": true,
            "interface_count": 2,
            "private_ipv4_count": 1,
            "link_local_ipv4_count": 0,
            "issues": []
        }),
    );
    map.insert(
        "diagnose",
        json!({
            "platform": platform,
            "event_count": 10,
            "driver_count": 120,
            "coverage": {"source": "system", "from":"2026-12-29T10:00:00Z", "to":"2026-12-30T10:00:00Z", "count": 10, "driver_count": 120, "truncated": false, "issues": []},
            "findings": [],
            "timeline_truncated": false,
            "issues": []
        }),
    );
    map
}

fn make_bundle(
    session: &str,
    recorded_utc: &str,
    platform: &str,
    overrides: impl FnOnce(&mut BTreeMap<&'static str, Value>),
) -> Vec<Value> {
    let mut results = default_bundle_results(platform);
    overrides(&mut results);
    BUNDLE_KINDS
        .iter()
        .enumerate()
        .map(|(i, kind)| {
            json!({
                "bundle_version": 1,
                "focus": "basic",
                "session": session,
                "recorded_utc": recorded_utc,
                "kind": kind,
                "id": i + 1,
                "event": "completed",
                "result": results.get(kind).unwrap().clone()
            })
        })
        .collect()
}

fn join_row(
    id: u8,
    session: Option<&str>,
    recorded_utc: Option<&str>,
    kind: &str,
    event: Option<&str>,
    reason: Option<&str>,
    result: Value,
) -> Value {
    let mut row = json!({
        "id": id,
        "kind": kind,
        "result": result
    });
    if let Some(s) = session {
        row["session"] = json!(s);
    }
    if let Some(t) = recorded_utc {
        row["recorded_utc"] = json!(t);
    }
    if let Some(e) = event {
        row["event"] = json!(e);
    }
    if let Some(r) = reason {
        row["reason"] = json!(r);
    }
    row
}

fn assert_no_sentinels(text: &str) {
    for sentinel in [
        SENTINEL_SECRET,
        SENTINEL_URL,
        SENTINEL_LINK,
        SENTINEL_ANSI,
        "evil.example",
        "\u{1b}",
    ] {
        assert!(
            !text.contains(sentinel),
            "输出意外包含不可信哨兵文本 `{sentinel}`: {text}"
        );
    }
}

#[test]
fn normal_bundle_and_join_diff_summary_and_markdown() {
    let dir = tempfile::tempdir().unwrap();
    let sess_a = "0123456789abcdef0123456789abcdef";
    let sess_b = "fedcba9876543210fedcba9876543210";

    let before_rows = make_bundle(sess_a, "2026-12-30T10:00:00Z", "windows", |m| {
        m.get_mut("system").unwrap()["collected_utc"] = json!("2026-12-30T10:00:00Z");
        m.get_mut("system").unwrap()["firmware"] = json!("F.10");
        m.get_mut("drivers").unwrap()["problem_count"] = json!(1);
        m.get_mut("drivers").unwrap()["problems"] = json!([{"class": "DISPLAY", "code": 43}]);
        m.get_mut("diagnose").unwrap()["findings"] = json!([
            {"source": "Display", "id": 4101, "count": 2, "latest_utc": "2026-12-30T09:50:00Z"}
        ]);
    });
    let after_rows = make_bundle(sess_b, "2026-12-31T10:00:00Z", "windows", |m| {
        m.get_mut("system").unwrap()["boot_utc"] = json!("2026-12-31T08:30:00Z");
        m.get_mut("system").unwrap()["collected_utc"] = json!("2026-12-31T10:00:00Z");
        // 含注入的恶意版本号必须被过滤丢弃
        m.get_mut("system").unwrap()["firmware"] = json!(format!("F.12 {SENTINEL_LINK}"));
        m.get_mut("hardware").unwrap()["memory_bytes"] = json!(34_359_738_368u64);
        m.get_mut("hardware").unwrap()["gpu"] =
            json!(["NVIDIA GeForce RTX 4060", "Intel(R) UHD Graphics"]);
        m.get_mut("disk").unwrap()["volumes"][0]["free_bytes"] = json!(150_000_000_000u64);
        m.get_mut("battery").unwrap()["batteries"][0]["full_mwh"] = json!(44500);
        m.get_mut("battery").unwrap()["batteries"][0]["cycles"] = json!(102);
        m.get_mut("diagnose").unwrap()["findings"] = json!([
            {"source": "Display", "id": 4101, "count": 1, "latest_utc": "2026-12-31T09:10:00.05Z"}
        ]);
    });

    let before_path = write_jsonl(dir.path(), "before.jsonl", &before_rows);
    let after_path = write_jsonl(dir.path(), "after.jsonl", &after_rows);

    let summary = diff_summary(&before_path, &after_path);
    assert_eq!(summary["platform"], "windows");
    assert_eq!(summary["legacy_unverified"], false);
    assert_eq!(summary["before"]["bundle"], true);
    assert_eq!(summary["before"]["has_session"], true);
    assert_eq!(summary["after"]["bundle"], true);
    assert_eq!(summary["after"]["has_session"], true);
    assert!(summary["warnings"].as_array().unwrap().is_empty());
    assert!(
        summary["limitations"]
            .as_array()
            .unwrap()
            .contains(&json!("single_snapshot_only"))
    );
    assert!(summary["guidance"].is_object());

    // 不泄露原始 32 位 hex session
    let summary_text = summary.to_string();
    assert!(!summary_text.contains(sess_a) && !summary_text.contains(sess_b));
    assert_no_sentinels(&summary_text);

    // 校验 10 大主题全部存在
    let topics = summary["topics"].as_object().unwrap();
    for topic in ALL_TOPICS {
        assert!(topics.contains_key(topic), "缺少主题 {topic}");
    }
    assert_eq!(topics["monitor"]["status"], "both_missing");
    assert_eq!(topics["system"]["summary"]["boot_utc"]["changed"], true);
    assert_eq!(
        topics["system"]["summary"]["firmware"]["after"],
        Value::Null
    );
    assert_eq!(
        topics["hardware"]["summary"]["memory_bytes"]["delta"],
        17_179_869_184i64
    );
    assert_eq!(
        topics["disk"]["summary"]["system_volume_free_bytes_delta"],
        50_000_000_000i64
    );
    assert_eq!(topics["battery"]["summary"]["full_delta"], -500);
    assert_eq!(topics["battery"]["summary"]["cycles_delta"], 2);
    assert_eq!(
        topics["performance"]["summary"]["single_snapshot_only"],
        true
    );
    assert_eq!(topics["diagnose"]["summary"]["event_count"]["before"], 10);
    assert_eq!(
        topics["diagnose"]["summary"]["finding_changes"][0]["delta"],
        -1
    );

    // 默认格式与显式 markdown 格式均应返回完整中文对比报告
    for fmt in [None, Some("markdown")] {
        let out = diff_cmd(&before_path, &after_path, fmt);
        assert!(out.status.success() && out.stderr.is_empty());
        let md = String::from_utf8(out.stdout).unwrap();
        assert!(md.starts_with("# MendLAN 对比报告"));
        assert!(md.contains("## 筛查建议变化"));
        assert!(md.contains("## 主题对比明细"));
        assert!(md.contains("## 客观声明"));
        assert!(md.contains("单次快照仅供参考"));
        assert!(md.contains("系统重启"));
        assert!(md.contains("请确认两份记录来自同一设备"));
        assert!(!md.contains("Some(") && !md.contains("None"));
        assert!(!md.contains(sess_a) && !md.contains(sess_b));
        assert_no_sentinels(&md);
    }

    // 同时验证 join --save JSONL 格式（非 bundle）可正常对比
    let j_before = write_jsonl(
        dir.path(),
        "join_before.jsonl",
        &[join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:00Z"),
            "network",
            Some("completed"),
            None,
            json!({"topic":"network","platform":"linux","gateway_configured":false,"dns_configured":true,"interface_count":1,"ipv6_count":1,"ipv6_gateway_configured":false,"ipv4_count":-1}),
        )],
    );
    let j_after = write_jsonl(
        dir.path(),
        "join_after.jsonl",
        &[join_row(
            1,
            Some(sess_b),
            Some("2026-12-31T10:00:00Z"),
            "network",
            Some("completed"),
            None,
            json!({"topic":"network","platform":"linux","gateway_configured":true,"dns_configured":true,"interface_count":2,"ipv6_count":3,"ipv6_gateway_configured":true,"ipv4_count":1,"ipv6_dns_configured":true}),
        )],
    );
    let j_sum = diff_summary(&j_before, &j_after);
    let net = &j_sum["topics"]["network"]["summary"];
    assert_eq!(net["ipv6_count"]["delta"], 2);
    assert_eq!(net["ipv6_gateway_configured"]["changed"], true);
    assert!(net["ipv4_count"]["delta"].is_null());
    assert!(net["ipv6_dns_configured"]["changed"].is_null());
    assert_eq!(j_sum["platform"], "linux");
    assert_eq!(j_sum["before"]["bundle"], false);
    assert_eq!(
        j_sum["topics"]["network"]["summary"]["gateway_configured"]["changed"],
        true
    );
    assert_eq!(
        j_sum["topics"]["network"]["summary"]["interface_count"]["delta"],
        1
    );
}

#[test]
fn guidance_three_categories_and_semantic_redlines() {
    let dir = tempfile::tempdir().unwrap();
    let sess_a = "11111111111111111111111111111111";
    let sess_b = "22222222222222222222222222222222";

    // 修前：crash 触发（持续），drivers 触发（修后完成未触发），disk 触发（修后失败），battery 缺失，performance 正常
    let before_rows = vec![
        join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:00Z"),
            "crash",
            Some("completed"),
            None,
            json!({"topic":"crash","platform":"windows","minidump_count":1,"bugchecks":[]}),
        ),
        join_row(
            2,
            Some(sess_a),
            Some("2026-12-30T10:00:01Z"),
            "drivers",
            Some("completed"),
            None,
            json!({"topic":"drivers","platform":"windows","problems":[{"class":"DISPLAY","code":43}]}),
        ),
        join_row(
            3,
            Some(sess_a),
            Some("2026-12-30T10:00:02Z"),
            "disk",
            Some("completed"),
            None,
            json!({"topic":"disk","platform":"windows","volumes":[{"system":true,"bytes":1000,"free_bytes":50}]}),
        ),
        join_row(
            4,
            Some(sess_a),
            Some("2026-12-30T10:00:03Z"),
            "performance",
            Some("completed"),
            None,
            json!({"topic":"performance","platform":"windows","cpu_percent":20.0}),
        ),
    ];

    // 修后：crash 仍触发（persisting），drivers 正常（not_observed_in_after + completed），
    // disk 失败（not_observed_in_after + failed），battery 新增（new + before missing），performance 高占用（new + before completed）
    let after_rows = vec![
        join_row(
            1,
            Some(sess_b),
            Some("2026-12-31T10:00:00Z"),
            "crash",
            Some("completed"),
            None,
            json!({"topic":"crash","platform":"windows","minidump_count":2,"bugchecks":[]}),
        ),
        join_row(
            2,
            Some(sess_b),
            Some("2026-12-31T10:00:01Z"),
            "drivers",
            Some("completed"),
            None,
            json!({"topic":"drivers","platform":"windows","problems":[]}),
        ),
        join_row(
            3,
            Some(sess_b),
            Some("2026-12-31T10:00:02Z"),
            "disk",
            Some("failed"),
            Some("timeout"),
            Value::Null,
        ),
        join_row(
            4,
            Some(sess_b),
            Some("2026-12-31T10:00:03Z"),
            "battery",
            Some("completed"),
            None,
            json!({"topic":"battery","platform":"windows","batteries":[{"design_mwh":50000,"full_mwh":30000}]}),
        ),
        join_row(
            5,
            Some(sess_b),
            Some("2026-12-31T10:00:04Z"),
            "performance",
            Some("completed"),
            None,
            json!({"topic":"performance","platform":"windows","cpu_percent":95.0}),
        ),
    ];

    let before_path = write_jsonl(dir.path(), "g_before.jsonl", &before_rows);
    let after_path = write_jsonl(dir.path(), "g_after.jsonl", &after_rows);

    let sum = diff_summary(&before_path, &after_path);
    let guidance = &sum["guidance"];
    let new_items = guidance["new"].as_array().unwrap();
    let persisting_items = guidance["persisting"].as_array().unwrap();
    let not_obs_items = guidance["not_observed_in_after"].as_array().unwrap();

    assert_eq!(persisting_items.len(), 1);
    assert_eq!(persisting_items[0]["kind"], "crash");

    assert_eq!(new_items.len(), 2);
    let bat_new = new_items.iter().find(|x| x["kind"] == "battery").unwrap();
    assert_eq!(bat_new["before_status"], "missing");
    assert_eq!(bat_new["after_status"], "completed");
    let perf_new = new_items
        .iter()
        .find(|x| x["kind"] == "performance")
        .unwrap();
    assert_eq!(perf_new["before_status"], "completed");

    assert_eq!(not_obs_items.len(), 2);
    let drv_gone = not_obs_items
        .iter()
        .find(|x| x["kind"] == "drivers")
        .unwrap();
    assert_eq!(drv_gone["after_status"], "completed");
    let dsk_gone = not_obs_items.iter().find(|x| x["kind"] == "disk").unwrap();
    assert_eq!(dsk_gone["after_status"], "failed");

    let md =
        String::from_utf8(diff_cmd(&before_path, &after_path, Some("markdown")).stdout).unwrap();
    assert!(md.contains("修后采样未再触发，不单独证明根因已消除"));
    assert!(md.contains("修前该检查缺失或未完成"));
    assert!(md.contains("修后该检查未完成或缺失"));
    for forbidden in ["已恢复", "已修复", "已消除"] {
        let stripped = md
            .replace("不单独证明根因已消除", "")
            .replace("不能单独证明故障根因或确认已彻底修复", "");
        assert!(
            !stripped.contains(forbidden),
            "Markdown 出现禁用词 `{forbidden}`:\n{md}"
        );
    }
}

#[test]
fn cross_snapshot_pairing_and_anti_mismatch_rules() {
    let dir = tempfile::tempdir().unwrap();
    let sess_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let sess_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    // 1. Battery: 单块同单位（uwh）成功配对
    let bat_ok_a = write_jsonl(
        dir.path(),
        "bat_ok_a.jsonl",
        &[join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:00Z"),
            "battery",
            Some("completed"),
            None,
            json!({"topic":"battery","platform":"linux","design_uwh":60_000_000,"full_uwh":48_000_000,"cycles":50}),
        )],
    );
    let bat_ok_b = write_jsonl(
        dir.path(),
        "bat_ok_b.jsonl",
        &[join_row(
            1,
            Some(sess_b),
            Some("2026-12-31T10:00:00Z"),
            "battery",
            Some("completed"),
            None,
            json!({"topic":"battery","platform":"linux","design_uwh":60_000_000,"full_uwh":54_000_000,"cycles":55}),
        )],
    );
    let sum = diff_summary(&bat_ok_a, &bat_ok_b);
    let bat = &sum["topics"]["battery"]["summary"];
    assert_eq!(bat["paired"], true);
    assert_eq!(bat["unit"], "uwh");
    assert_eq!(bat["full_delta"], 6_000_000);
    assert_eq!(bat["health_percent_before"], 80.0);
    assert_eq!(bat["health_percent_after"], 90.0);
    assert_eq!(bat["health_percent_delta"], 10.0);
    assert_eq!(bat["cycles_delta"], 5);

    // 2. Battery 拒配表驱动测试：多块电池、异单位、battery_links_partial、根级冲突数组
    let bat_unpaired_cases = [
        (
            "multi_battery",
            json!({"topic":"battery","platform":"windows","batteries":[{"battery_id":0,"design_mwh":50000,"full_mwh":45000},{"battery_id":1,"design_mwh":50000,"full_mwh":45000}]}),
            json!({"topic":"battery","platform":"windows","batteries":[{"battery_id":0,"design_mwh":50000,"full_mwh":44000}]}),
        ),
        (
            "unit_mismatch",
            json!({"topic":"battery","platform":"windows","batteries":[{"design_mwh":50000,"full_mwh":45000}]}),
            json!({"topic":"battery","platform":"windows","batteries":[{"design_mah":4000,"full_mah":3800}]}),
        ),
        (
            "links_partial",
            json!({"topic":"battery","platform":"windows","batteries":[{"design_mwh":50000,"full_mwh":45000}],"issues":["battery_links_partial"]}),
            json!({"topic":"battery","platform":"windows","batteries":[{"design_mwh":50000,"full_mwh":46000}]}),
        ),
        (
            "root_array_conflict",
            json!({"topic":"battery","platform":"windows","batteries":[{"design_mwh":50000,"full_mwh":45000}],"charge_percent":[80,90]}),
            json!({"topic":"battery","platform":"windows","batteries":[{"design_mwh":50000,"full_mwh":46000}]}),
        ),
    ];

    for (label, b_res, a_res) in bat_unpaired_cases {
        let p_a = write_jsonl(
            dir.path(),
            &format!("bat_{label}_a.jsonl"),
            &[join_row(
                1,
                Some(sess_a),
                Some("2026-12-30T10:00:00Z"),
                "battery",
                Some("completed"),
                None,
                b_res,
            )],
        );
        let p_b = write_jsonl(
            dir.path(),
            &format!("bat_{label}_b.jsonl"),
            &[join_row(
                1,
                Some(sess_b),
                Some("2026-12-31T10:00:00Z"),
                "battery",
                Some("completed"),
                None,
                a_res,
            )],
        );
        let s = diff_summary(&p_a, &p_b);
        assert_eq!(
            s["topics"]["battery"]["summary"]["paired"], false,
            "{label}"
        );
        assert_eq!(
            s["topics"]["battery"]["summary"]["full_delta"],
            Value::Null,
            "{label}"
        );
        assert!(
            s["topics"]["battery"]["notes"]
                .as_array()
                .unwrap()
                .contains(&json!("battery_unpaired")),
            "{label}"
        );
        assert!(
            s["limitations"]
                .as_array()
                .unwrap()
                .contains(&json!("battery_unpaired")),
            "{label}"
        );
    }

    // 3. Disk: 唯一 system: true 卷（即使下标和 volume_id 不同）成功配对 + Unix 单系统卷配对
    let win_disk_a = write_jsonl(
        dir.path(),
        "win_disk_a.jsonl",
        &[join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:00Z"),
            "disk",
            Some("completed"),
            None,
            json!({
                "topic":"disk","platform":"windows",
                "volumes":[
                    {"volume_id":10,"system":false,"bytes":1000,"free_bytes":900},
                    {"volume_id":11,"system":true,"bytes":2000,"free_bytes":500}
                ]
            }),
        )],
    );
    let win_disk_b = write_jsonl(
        dir.path(),
        "win_disk_b.jsonl",
        &[join_row(
            1,
            Some(sess_b),
            Some("2026-12-31T10:00:00Z"),
            "disk",
            Some("completed"),
            None,
            json!({
                "topic":"disk","platform":"windows",
                "volumes":[
                    {"volume_id":99,"system":true,"bytes":2000,"free_bytes":800},
                    {"volume_id":100,"system":false,"bytes":1000,"free_bytes":100}
                ]
            }),
        )],
    );
    let win_sum = diff_summary(&win_disk_a, &win_disk_b);
    assert_eq!(
        win_sum["topics"]["disk"]["summary"]["system_volume_paired"],
        true
    );
    assert_eq!(
        win_sum["topics"]["disk"]["summary"]["system_volume_free_bytes_delta"],
        300
    );

    let unix_disk_a = write_jsonl(
        dir.path(),
        "unix_disk_a.jsonl",
        &[join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:00Z"),
            "disk",
            Some("completed"),
            None,
            json!({"topic":"disk","platform":"linux","system_volume_bytes":100_000,"free_bytes":25_000}),
        )],
    );
    let unix_disk_b = write_jsonl(
        dir.path(),
        "unix_disk_b.jsonl",
        &[join_row(
            1,
            Some(sess_b),
            Some("2026-12-31T10:00:00Z"),
            "disk",
            Some("completed"),
            None,
            json!({"topic":"disk","platform":"linux","system_volume_bytes":100_000,"free_bytes":40_000}),
        )],
    );
    let unix_sum = diff_summary(&unix_disk_a, &unix_disk_b);
    assert_eq!(
        unix_sum["topics"]["disk"]["summary"]["system_volume_paired"],
        true
    );
    assert_eq!(
        unix_sum["topics"]["disk"]["summary"]["system_volume_free_bytes_delta"],
        15_000
    );

    // 4. Disk 拒配表驱动测试：无 system: true 多卷（哪怕 volume_id 相同）、多个 system: true、单侧无卷
    let disk_unpaired_cases = [
        (
            "multi_no_system_flag",
            json!({"topic":"disk","platform":"windows","volumes":[{"volume_id":1,"bytes":1000,"free_bytes":100},{"volume_id":2,"bytes":2000,"free_bytes":500}]}),
            json!({"topic":"disk","platform":"windows","volumes":[{"volume_id":1,"bytes":1000,"free_bytes":200},{"volume_id":2,"bytes":2000,"free_bytes":600}]}),
        ),
        (
            "two_system_flags",
            json!({"topic":"disk","platform":"windows","volumes":[{"system":true,"bytes":1000,"free_bytes":100},{"system":true,"bytes":2000,"free_bytes":500}]}),
            json!({"topic":"disk","platform":"windows","volumes":[{"system":true,"bytes":1000,"free_bytes":200}]}),
        ),
        (
            "one_side_empty",
            json!({"topic":"disk","platform":"windows","volumes":[{"system":true,"bytes":1000,"free_bytes":100}]}),
            json!({"topic":"disk","platform":"windows","volumes":[]}),
        ),
    ];

    for (label, b_res, a_res) in disk_unpaired_cases {
        let p_a = write_jsonl(
            dir.path(),
            &format!("disk_{label}_a.jsonl"),
            &[join_row(
                1,
                Some(sess_a),
                Some("2026-12-30T10:00:00Z"),
                "disk",
                Some("completed"),
                None,
                b_res,
            )],
        );
        let p_b = write_jsonl(
            dir.path(),
            &format!("disk_{label}_b.jsonl"),
            &[join_row(
                1,
                Some(sess_b),
                Some("2026-12-31T10:00:00Z"),
                "disk",
                Some("completed"),
                None,
                a_res,
            )],
        );
        let s = diff_summary(&p_a, &p_b);
        assert_eq!(
            s["topics"]["disk"]["summary"]["system_volume_paired"], false,
            "{label}"
        );
        assert_eq!(
            s["topics"]["disk"]["summary"]["system_volume_free_bytes_delta"],
            Value::Null,
            "{label}"
        );
        assert!(
            s["topics"]["disk"]["notes"]
                .as_array()
                .unwrap()
                .contains(&json!("disk_volumes_unpaired")),
            "{label}"
        );
        assert!(
            s["limitations"]
                .as_array()
                .unwrap()
                .contains(&json!("disk_volumes_unpaired")),
            "{label}"
        );
    }
}

#[test]
fn input_validation_size_limits_and_no_untrusted_echo() {
    let dir = tempfile::tempdir().unwrap();
    let sess_a = "1234567890abcdef1234567890abcdef";
    let valid_path = write_jsonl(
        dir.path(),
        "valid.jsonl",
        &[join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:00Z"),
            "system",
            Some("completed"),
            None,
            json!({"topic":"system","platform":"windows"}),
        )],
    );

    let assert_rejected = |before: &Path, after: &Path, extra_secrets: &[&str]| {
        for fmt in [None, Some("summary"), Some("markdown")] {
            let out = diff_cmd(before, after, fmt);
            assert!(
                !out.status.success(),
                "预期被拒绝: before={:?}, after={:?}",
                before,
                after
            );
            assert!(out.stdout.is_empty(), "报错时 stdout 必须为空");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_no_sentinels(&stderr);
            for s in extra_secrets {
                assert!(!stderr.contains(s), "stderr 不应回显 `{s}`: {stderr}");
            }
        }
    };

    // 1. 拒绝 `-` 作为 <BEFORE> 或 <AFTER>
    assert_rejected(Path::new("-"), &valid_path, &[]);
    assert_rejected(&valid_path, Path::new("-"), &[]);
    assert_rejected(Path::new("-"), Path::new("-"), &[]);

    // 2. 拒绝目录路径（含中文/哨兵目录名）
    let bad_dir = dir.path().join(format!("维修_{SENTINEL_SECRET}_dir"));
    fs::create_dir(&bad_dir).unwrap();
    assert_rejected(&bad_dir, &valid_path, &["维修"]);
    assert_rejected(&valid_path, &bad_dir, &["维修"]);

    // 3. 拒绝符号链接
    let symlink_path = dir.path().join(format!("link_{SENTINEL_SECRET}.jsonl"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&valid_path, &symlink_path).unwrap();
        assert_rejected(&symlink_path, &valid_path, &["link_"]);
    }
    #[cfg(windows)]
    {
        match std::os::windows::fs::symlink_file(&valid_path, &symlink_path) {
            Ok(()) => {
                assert_rejected(&symlink_path, &valid_path, &["link_"]);
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::PermissionDenied
                    || e.raw_os_error() == Some(1314) => {}
            Err(e) => panic!("意外的符号链接创建错误: {e}"),
        }
    }

    // 4. 拒绝超过 8 MiB 的文件（8 MiB + 1 B）
    let huge_path = dir.path().join(format!("huge_{SENTINEL_SECRET}.jsonl"));
    let mut huge_data = vec![b' '; 8 * 1024 * 1024 + 1];
    huge_data[8 * 1024 * 1024] = b'\n';
    fs::write(&huge_path, huge_data).unwrap();
    assert_rejected(&huge_path, &valid_path, &["huge_"]);
    assert_rejected(&valid_path, &huge_path, &["huge_"]);

    // 5. 拒绝原始未脱敏报告、report summary、独立 monitor JSON、无末尾换行 JSONL、混合会话、敏感字段
    let raw_report = json!({
        "start": "2026-12-30T09:00:00Z",
        "end": "2026-12-30T10:00:00Z",
        "system": {"os": "Windows", "model": SENTINEL_SECRET},
        "drivers": [],
        "events": [{"time": "2026-12-30T09:10:00Z", "source": "Kernel-Power", "id": 41, "message": SENTINEL_URL}],
        "issues": [SENTINEL_ANSI]
    });
    let summary_json = json!({
        "findings": [],
        "timeline": [],
        "issues": [SENTINEL_LINK]
    });
    let standalone_monitor = json!({
        "platform": "windows",
        "gpu_provider": "none",
        "start_utc": "2026-12-30T09:00:00Z",
        "interval": 2,
        "duration": 4,
        "samples": [{"offset_ms": 0, "cost_ms": 10, "cpu_percent": 12.0, "message": SENTINEL_SECRET}]
    });
    let no_trailing_newline = format!(
        "{}",
        join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:00Z"),
            "system",
            Some("completed"),
            None,
            json!({"topic":"system","platform":"windows","note": SENTINEL_SECRET})
        )
    );
    let mixed_session = format!(
        "{}\n{}\n",
        join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:00Z"),
            "system",
            Some("completed"),
            None,
            json!({"topic":"system","platform":"windows"})
        ),
        join_row(
            2,
            Some("ffffffffffffffffffffffffffffffff"),
            Some("2026-12-30T10:01:00Z"),
            "hardware",
            Some("completed"),
            None,
            json!({"topic":"hardware","platform":"windows"})
        )
    );

    for (name, content) in [
        ("raw_report.json", format!("{raw_report}\n")),
        ("summary.json", format!("{summary_json}\n")),
        ("monitor.json", format!("{standalone_monitor}\n")),
        ("no_newline.jsonl", no_trailing_newline),
        ("mixed_session.jsonl", mixed_session),
    ] {
        let bad_file = dir.path().join(format!("维修_{SENTINEL_SECRET}_{name}"));
        fs::write(&bad_file, content).unwrap();
        assert_rejected(&bad_file, &valid_path, &["维修_", name]);
    }

    // 敏感字段拦截：message / stdout / path / hostname / serial_number
    for (idx, key) in ["message", "stdout", "path", "hostname", "serial_number"]
        .into_iter()
        .enumerate()
    {
        let mut res = json!({"topic":"system","platform":"windows"});
        res[key] = json!(format!(
            "{SENTINEL_SECRET} {SENTINEL_URL} {SENTINEL_LINK} {SENTINEL_ANSI}"
        ));
        let row = join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:00Z"),
            "system",
            Some("completed"),
            None,
            res,
        );
        let bad_file = write_jsonl(dir.path(), &format!("sensitive_{idx}.jsonl"), &[row]);
        assert_rejected(&bad_file, &valid_path, &[key]);
    }
}

#[test]
fn cross_platform_rejection_same_session_and_legacy_unverified() {
    let dir = tempfile::tempdir().unwrap();
    let sess_lower = "abcdef0123456789abcdef0123456789";
    let sess_upper = "ABCDEF0123456789ABCDEF0123456789";

    let win = write_jsonl(
        dir.path(),
        &format!("win_{SENTINEL_SECRET}.jsonl"),
        &[join_row(
            1,
            Some(sess_lower),
            Some("2026-12-30T10:00:00Z"),
            "system",
            Some("completed"),
            None,
            json!({"topic":"system","platform":"windows"}),
        )],
    );
    let lin = write_jsonl(
        dir.path(),
        &format!("lin_{SENTINEL_URL}.jsonl").replace(['/', ':'], "_"),
        &[join_row(
            1,
            Some("00000000000000000000000000000001"),
            Some("2026-12-31T10:00:00Z"),
            "system",
            Some("completed"),
            None,
            json!({"topic":"system","platform":"linux"}),
        )],
    );

    // 1. 跨平台拒绝且 stdout 为空、stderr 无不可信内容
    let out = diff_cmd(&win, &lin, Some("summary"));
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_no_sentinels(&stderr);
    assert!(!stderr.contains("win_"));

    // 2. 相同非空 session（大小写差异）触发 same_session 且不泄露原始 token
    let win_same_sess = write_jsonl(
        dir.path(),
        "win_same.jsonl",
        &[join_row(
            1,
            Some(sess_upper),
            Some("2026-12-31T10:00:00Z"),
            "system",
            Some("completed"),
            None,
            json!({"topic":"system","platform":"windows"}),
        )],
    );
    let same_sum = diff_summary(&win, &win_same_sess);
    assert!(
        same_sum["warnings"]
            .as_array()
            .unwrap()
            .contains(&json!("same_session"))
    );
    let same_text = same_sum.to_string();
    assert!(!same_text.contains(sess_lower) && !same_text.contains(sess_upper));

    let same_md =
        String::from_utf8(diff_cmd(&win, &win_same_sess, Some("markdown")).stdout).unwrap();
    assert!(same_md.contains("same_session"));
    assert!(!same_md.contains(sess_lower) && !same_md.contains(sess_upper));

    // 3. 任一侧为旧版无 session 记录时 legacy_unverified == true
    let legacy_row = write_jsonl(
        dir.path(),
        "legacy.jsonl",
        &[join_row(
            1,
            None,
            None,
            "system",
            None,
            None,
            json!({"topic":"system","platform":"windows"}),
        )],
    );
    let leg_sum = diff_summary(&legacy_row, &win);
    assert_eq!(leg_sum["legacy_unverified"], true);
    assert_eq!(leg_sum["before"]["legacy_unverified"], true);
    assert_eq!(leg_sum["before"]["has_session"], false);
    assert_eq!(leg_sum["after"]["legacy_unverified"], false);
    assert_eq!(leg_sum["after"]["has_session"], true);
    assert!(
        leg_sum["warnings"]
            .as_array()
            .unwrap()
            .contains(&json!("legacy_unverified"))
    );

    let leg_md = String::from_utf8(diff_cmd(&legacy_row, &win, Some("markdown")).stdout).unwrap();
    assert!(leg_md.contains("无法核实是否来自同一设备"));
}

#[test]
fn multiple_snapshots_missing_failed_and_limitations() {
    let dir = tempfile::tempdir().unwrap();
    let sess_a = "11112222333344445555666677778888";
    let sess_b = "88887777666655554444333322221111";

    let before_rows = vec![
        join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:00Z"),
            "drivers",
            Some("completed"),
            None,
            json!({"topic":"drivers","platform":"windows","problem_count":3,"loaded_count":100}),
        ),
        join_row(
            2,
            Some(sess_a),
            Some("2026-12-30T10:01:00Z"),
            "drivers",
            Some("completed"),
            None,
            json!({"topic":"drivers","platform":"windows","problem_count":1,"loaded_count":105,"issues":["drivers_limit"]}),
        ),
        join_row(
            3,
            Some(sess_a),
            Some("2026-12-30T10:02:00Z"),
            "drivers",
            Some("failed"),
            Some("timeout"),
            Value::Null,
        ),
        join_row(
            4,
            Some(sess_a),
            Some("2026-12-30T10:03:00Z"),
            "network",
            Some("completed"),
            None,
            json!({"topic":"network","platform":"windows","gateway_configured":true,"dns_configured":true,"interface_count":2}),
        ),
        join_row(
            5,
            Some(sess_a),
            Some("2026-12-30T10:04:00Z"),
            "crash",
            Some("cancelled"),
            Some("cancelled"),
            Value::Null,
        ),
    ];

    let after_rows = vec![
        join_row(
            1,
            Some(sess_b),
            Some("2026-12-31T10:00:00Z"),
            "drivers",
            Some("completed"),
            None,
            json!({"topic":"drivers","platform":"windows","problem_count":0,"loaded_count":106}),
        ),
        join_row(
            2,
            Some(sess_b),
            Some("2026-12-31T10:01:00Z"),
            "hardware",
            Some("completed"),
            None,
            json!({"topic":"hardware","platform":"windows","memory_bytes":16_000_000_000u64}),
        ),
        join_row(
            3,
            Some(sess_b),
            Some("2026-12-31T10:02:00Z"),
            "crash",
            Some("failed"),
            Some("access_denied"),
            Value::Null,
        ),
        join_row(
            4,
            Some(sess_b),
            Some("2026-12-31T10:03:00Z"),
            "diagnose",
            Some("completed"),
            None,
            json!({
                "platform":"windows",
                "coverage":{"event_count":5,"driver_count":10,"truncated":true,"issues":["events_access_denied"]},
                "findings":[],
                "timeline_truncated":true,
                "issues":[]
            }),
        ),
    ];

    let p_a = write_jsonl(dir.path(), "multi_a.jsonl", &before_rows);
    let p_b = write_jsonl(dir.path(), "multi_b.jsonl", &after_rows);

    let sum = diff_summary(&p_a, &p_b);
    let lims = sum["limitations"].as_array().unwrap();
    for expected in [
        "multiple_snapshots_used_latest",
        "later_attempt_failed",
        "incomplete_topic_coverage",
        "topic_issues_present",
    ] {
        assert!(
            lims.contains(&json!(expected)),
            "limitations 缺少 `{expected}`: {lims:?}"
        );
    }

    // drivers 必须选取 id=2（最后一条 completed），而非 id=1 或 id=3
    let drv = &sum["topics"]["drivers"];
    assert_eq!(drv["status"], "compared");
    assert_eq!(drv["before_id"], 2);
    assert_eq!(drv["after_id"], 1);
    assert_eq!(drv["summary"]["problem_count"]["before"], 1);
    assert_eq!(drv["summary"]["problem_count"]["delta"], -1);
    assert!(
        drv["notes"]
            .as_array()
            .unwrap()
            .contains(&json!("multiple_snapshots_used_latest"))
    );

    // 缺失 / 失败 / 受限项如实体现
    assert_eq!(sum["topics"]["network"]["status"], "before_only");
    assert_eq!(sum["topics"]["hardware"]["status"], "after_only");
    assert_eq!(sum["topics"]["crash"]["status"], "both_failed");
    assert_eq!(sum["topics"]["crash"]["before_event"], "cancelled");
    assert_eq!(sum["topics"]["crash"]["before_issue"], "cancelled");
    assert_eq!(sum["topics"]["crash"]["after_event"], "failed");
    assert_eq!(sum["topics"]["crash"]["after_issue"], "access_denied");
    assert_eq!(sum["topics"]["diagnose"]["status"], "after_only");

    let md = String::from_utf8(diff_cmd(&p_a, &p_b, Some("markdown")).stdout).unwrap();
    let stripped = md
        .replace("不单独证明根因已消除", "")
        .replace("不能单独证明故障根因或确认已彻底修复", "");
    for forbidden in ["已恢复", "已修复", "已消除"] {
        assert!(
            !stripped.contains(forbidden),
            "Markdown 出现禁用词 `{forbidden}`:\n{md}"
        );
    }
    assert!(md.contains("access_denied") && md.contains("drivers_limit"));
}

#[test]
fn monitor_topic_diff_metrics_gaps_and_issues() {
    let dir = tempfile::tempdir().unwrap();
    let sess_a = "aaaa1111aaaa1111aaaa1111aaaa1111";
    let sess_b = "bbbb2222bbbb2222bbbb2222bbbb2222";

    let mon_a = json!({
        "platform": "windows",
        "gpu_provider": "nvidia-smi",
        "start_utc": "2026-12-30T10:00:00Z",
        "interval": 2,
        "duration": 6,
        "samples": [
            {
                "offset_ms": 0, "cost_ms": 20,
                "cpu_percent": 40.0,
                "memory_used_bytes": 4_000_000_000u64,
                "disk_mb_per_second": 50.0,
                "gpu_percent": 30.0,
                "vram_used_bytes": 1_000_000_000u64,
                "gpu_temp_c": 60.0,
                "gpu_power_w": 45.0
            },
            {
                "offset_ms": 2000, "cost_ms": 0,
                "issue": "missed_slot"
            },
            {
                "offset_ms": 4000, "cost_ms": 25,
                "cpu_percent": 80.0,
                "memory_used_bytes": 6_000_000_000u64,
                "disk_mb_per_second": 120.0,
                "gpu_percent": 75.0,
                "vram_used_bytes": 2_000_000_000u64,
                "gpu_temp_c": 72.0,
                "gpu_power_w": 85.0
            }
        ]
    });

    let mon_b = json!({
        "platform": "windows",
        "gpu_provider": "nvidia-smi",
        "start_utc": "2026-12-31T10:00:00Z",
        "interval": 2,
        "duration": 6,
        "samples": [
            {
                "offset_ms": 0, "cost_ms": 15,
                "cpu_percent": 35.0,
                "memory_used_bytes": 4_500_000_000u64,
                "disk_mb_per_second": 40.0,
                "gpu_percent": 25.0,
                "vram_used_bytes": 1_500_000_000u64,
                "gpu_temp_c": 58.0,
                "gpu_power_w": 40.0
            },
            {
                "offset_ms": 2000, "cost_ms": 18,
                "cpu_percent": 50.0,
                "memory_used_bytes": 5_000_000_000u64,
                "disk_mb_per_second": 80.0,
                "gpu_percent": 45.0,
                "vram_used_bytes": 1_800_000_000u64,
                "gpu_temp_c": 65.0,
                "gpu_power_w": 60.0
            },
            {
                "offset_ms": 4000, "cost_ms": 19,
                "cpu_percent": 45.0,
                "memory_used_bytes": 4_800_000_000u64,
                "disk_mb_per_second": 70.0,
                "gpu_percent": 40.0,
                "vram_used_bytes": 1_600_000_000u64,
                "gpu_temp_c": 62.0,
                "gpu_power_w": 55.0
            }
        ]
    });

    // 附加超过 64 条的事件（拆成两条 logs 记录满足单行 <= 64 条上限）以触发 events_truncated
    let make_events = |count: usize| -> Vec<Value> {
        (0..count)
            .map(|i| {
                json!({
                    "time": format!("2026-12-30T10:00:{:02}Z", i % 6),
                    "source": "Display",
                    "id": 4101
                })
            })
            .collect()
    };

    let rows_a = vec![
        join_row(
            1,
            Some(sess_a),
            Some("2026-12-30T10:00:10Z"),
            "monitor",
            Some("completed"),
            None,
            mon_a,
        ),
        join_row(
            2,
            Some(sess_a),
            Some("2026-12-30T10:00:11Z"),
            "logs",
            Some("completed"),
            None,
            json!({"query":{"messages":false},"events": make_events(35)}),
        ),
        join_row(
            3,
            Some(sess_a),
            Some("2026-12-30T10:00:12Z"),
            "logs",
            Some("completed"),
            None,
            json!({"query":{"messages":false},"events": make_events(35)}),
        ),
    ];
    let rows_b = vec![join_row(
        1,
        Some(sess_b),
        Some("2026-12-31T10:00:10Z"),
        "monitor",
        Some("completed"),
        None,
        mon_b,
    )];

    let p_a = write_jsonl(dir.path(), "mon_a.jsonl", &rows_a);
    let p_b = write_jsonl(dir.path(), "mon_b.jsonl", &rows_b);

    let sum = diff_summary(&p_a, &p_b);
    let mon = &sum["topics"]["monitor"];
    assert_eq!(mon["status"], "compared");
    let msum = &mon["summary"];
    assert_eq!(msum["gpu_provider"]["before"], "nvidia-smi");
    assert_eq!(msum["gap_slot_count"]["before"], 1);
    assert_eq!(msum["gap_slot_count"]["after"], 0);
    assert_eq!(msum["gap_slot_count"]["delta"], -1);
    assert_eq!(msum["events_truncated"]["before"], true);
    assert_eq!(msum["events_truncated"]["after"], false);
    assert_eq!(msum["sample_issues"]["before"], json!(["missed_slot"]));
    assert_eq!(msum["sample_issues"]["after"], json!([]));
    assert_eq!(msum["sample_issues"]["removed"], json!(["missed_slot"]));

    let metrics = &msum["metrics"];
    for key in [
        "cpu_percent",
        "memory_used_bytes",
        "disk_mb_per_second",
        "gpu_percent",
        "vram_used_bytes",
        "gpu_temp_c",
        "gpu_power_w",
    ] {
        assert!(metrics.get(key).is_some(), "缺少监控指标 {key}");
        assert_eq!(metrics[key]["before_missing"], 1, "{key}");
        assert_eq!(metrics[key]["after_missing"], 0, "{key}");
        assert_eq!(metrics[key]["delta_missing"], -1, "{key}");
    }
    assert_eq!(metrics["cpu_percent"]["before_high"], 80.0);
    assert_eq!(metrics["cpu_percent"]["after_high"], 50.0);
    assert_eq!(metrics["cpu_percent"]["delta_high"], -30.0);
    assert_eq!(metrics["gpu_temp_c"]["before_high"], 72.0);
    assert_eq!(metrics["gpu_temp_c"]["after_high"], 65.0);
    assert_eq!(metrics["gpu_power_w"]["before_high"], 85.0);
    assert_eq!(metrics["gpu_power_w"]["after_high"], 60.0);

    assert!(
        sum["limitations"]
            .as_array()
            .unwrap()
            .contains(&json!("topic_issues_present"))
    );

    let md = String::from_utf8(diff_cmd(&p_a, &p_b, Some("markdown")).stdout).unwrap();
    assert!(md.contains("### monitor"));
    assert!(md.contains("missed_slot"));
}

fn sample(id: u8, kind: &str, mut data: Value) -> Value {
    data["topic"] = json!(kind);
    data["platform"] = json!("windows");
    join_row(
        id,
        Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        Some("2026-12-30T12:00:00Z"),
        kind,
        Some("completed"),
        None,
        data,
    )
}

fn compare_samples(before: &[Value], after: &[Value]) -> (Value, String) {
    let dir = tempfile::tempdir().unwrap();
    let b = write_jsonl(dir.path(), "b.jsonl", before);
    let a = write_jsonl(dir.path(), "a.jsonl", after);
    let summary = diff_summary(&b, &a);
    let md = diff_cmd(&b, &a, None);
    assert!(md.status.success());
    (summary, String::from_utf8(md.stdout).unwrap())
}

#[test]
fn regression_missing_partial_and_zero_readings() {
    let before = [
        sample(1, "disk", json!({"smart_predict_failure":[true]})),
        sample(
            2,
            "drivers",
            json!({"problem_count":1,"problems":[{"class":"DISPLAY","code":43}]}),
        ),
        sample(
            3,
            "diagnose",
            json!({"coverage":{"source":"system","from":"2026-12-29T10:00:00Z","to":"2026-12-30T10:00:00Z"},"event_count":7,"findings":[{"source":"Display","id":4101,"count":7}]}),
        ),
    ];
    let mut after = [
        sample(1, "disk", json!({"smart_predict_failure":[false]})),
        sample(2, "drivers", json!({"problem_count":0,"problems":[]})),
        sample(
            3,
            "diagnose",
            json!({"coverage":{"source":"system","from":"2026-12-29T10:00:00Z","to":"2026-12-30T10:00:00Z"},"event_count":0,"findings":[]}),
        ),
    ];
    let (j, _) = compare_samples(&before, &after);
    let t = &j["topics"];
    assert_eq!(t["disk"]["summary"]["smart_anomaly_count"]["delta"], -1);
    assert_eq!(t["drivers"]["summary"]["problem_changes"][0]["delta"], -1);
    assert_eq!(t["diagnose"]["summary"]["finding_changes"][0]["delta"], -7);
    after[0] = sample(1, "disk", json!({"issues":["smart_unavailable"]}));
    after[1] = sample(
        2,
        "drivers",
        json!({"problem_count":25,"problems":vec![json!({"class":"NET","code":10});24]}),
    );
    after[2]["result"]["issues"] = json!(["events_access_denied"]);
    let (j, md) = compare_samples(&before, &after);
    let t = &j["topics"];
    for (change, field) in [
        (&t["disk"]["summary"]["smart_anomaly_count"], "after"),
        (
            &t["drivers"]["summary"]["problem_changes"][0],
            "after_count",
        ),
        (
            &t["diagnose"]["summary"]["finding_changes"][0],
            "after_count",
        ),
        (&t["diagnose"]["summary"]["event_count"], "after"),
    ] {
        assert_eq!(change.get(field), Some(&Value::Null));
        assert_eq!(change.get("delta"), Some(&Value::Null));
    }
    assert_eq!(j["guidance"]["not_comparable"].as_array().unwrap().len(), 3);
    assert_eq!(j["guidance"]["not_observed_in_after"], json!([]));
    assert!(md.contains("SMART 异常：1 -> 数据不足"));
    assert!(md.contains("DISPLAY` code 43: 1 -> 数据不足"));
    assert!(md.contains("Display #4101`：7 -> 数据不足"));
}

#[test]
fn regression_log_scopes() {
    let app = sample(
        1,
        "logs",
        json!({"query":{"messages":false,"channel":"application","level":"info","from":"2026-12-30T09:00:00Z","to":"2026-12-30T10:00:00Z","page":1,"limit":20,"id":[1000,1002]},"events":[{"source":"Application Error","id":1000,"time":"2026-12-30T09:30:00Z"}]}),
    );
    let mut system = app.clone();
    system["result"]["query"]["channel"] = json!("system");
    system["result"]["events"] = json!([]);
    let before = [app.clone()];
    let mut empty = app.clone();
    empty["result"]["events"] = json!([]);
    let (j, _) = compare_samples(&before, &[empty]);
    assert_eq!(j["guidance"]["not_observed_in_after"][0]["kind"], "logs");
    let mut shifted = app.clone();
    shifted["result"]["query"]["from"] = json!("2026-12-31T09:00:00Z");
    shifted["result"]["query"]["to"] = json!("2026-12-31T10:00:00Z");
    shifted["result"]["events"][0]["time"] = json!("2026-12-31T09:30:00Z");
    shifted["result"]["query"]["id"] = json!([1002, 1000]);
    for mut rows in [[shifted.clone(), system.clone()], [system.clone(), shifted]] {
        rows[1]["id"] = json!(2);
        let (j, _) = compare_samples(&before, &rows);
        assert_eq!(j["guidance"]["persisting"][0]["kind"], "logs");
        assert_eq!(j["guidance"]["not_observed_in_after"], json!([]));
    }
    for (field, value) in [
        ("channel", json!("system")),
        ("source", json!("Application Error")),
        ("id", json!([1000])),
        ("level", json!("error")),
        ("page", json!(2)),
        ("limit", json!(5)),
        ("from", json!("2026-12-30T08:00:00Z")),
        ("has_more", json!(true)),
        ("truncated", json!(true)),
    ] {
        let mut row = app.clone();
        row["result"]["events"] = json!([]);
        if matches!(field, "has_more" | "truncated") {
            row["result"][field] = value;
        } else {
            row["result"]["query"][field] = value;
        }
        let (j, md) = compare_samples(&before, &[row]);
        assert_eq!(
            j["guidance"]["not_comparable"][0]["kind"], "logs",
            "{field}"
        );
        assert_eq!(j["guidance"]["not_observed_in_after"], json!([]));
        assert!(md.contains("无法比较"));
    }
}

#[test]
fn regression_boot_interval() {
    let first = sample(
        1,
        "system",
        json!({"boot_utc":"2026-12-30T07:00:00Z","collected_utc":"2026-12-30T08:00:00Z"}),
    );
    for (boot, at, likely) in [
        ("07:00:01", Some("10:00:00"), false),
        ("09:00:00", None, false),
        ("09:00:00", Some("10:00:00"), true),
        ("11:00:00", Some("10:00:00"), false),
    ] {
        let second = sample(
            1,
            "system",
            json!({"boot_utc":format!("2026-12-30T{boot}Z"),"collected_utc":at.map(|s|format!("2026-12-30T{s}Z"))}),
        );
        let (_, md) = compare_samples(std::slice::from_ref(&first), &[second]);
        assert_eq!(md.contains("重启"), likely);
        assert!(md.contains("事件记录"));
    }
}

#[test]
fn regression_version_privacy() {
    let good = sample(
        1,
        "system",
        json!({"firmware":"F.12","version":"10.0.26100","build":"24D81"}),
    );
    for raw in [
        "customer-host42.example.org",
        "192.168.1.1",
        "SN12345678",
        "PC-9988",
    ] {
        let bad = sample(
            1,
            "system",
            json!({"firmware":raw,"version":raw,"build":raw}),
        );
        let (j, md) = compare_samples(std::slice::from_ref(&good), &[bad]);
        for text in [j.to_string(), md] {
            assert!(!text.contains(raw));
            for safe in ["F.12", "10.0.26100", "24D81"] {
                assert!(text.contains(safe));
            }
        }
    }
}

#[test]
fn compare_diagnosis_only_for_equivalent_windows_and_sources() {
    let first = sample(
        1,
        "diagnose",
        json!({
            "coverage":{"from":"2026-01-01T00:00:00Z","to":"2026-01-04T00:00:00Z","source":"system"},
            "event_count":6,"findings":[{"source":"Display","id":4101,"count":6}]
        }),
    );
    let mut last = sample(
        1,
        "diagnose",
        json!({
            "coverage":{"from":"2026-01-04T00:00:00Z","to":"2026-01-05T00:00:00Z","source":"system"},
            "coverage":{"source":"system","from":"2026-12-29T10:00:00Z","to":"2026-12-30T10:00:00Z"},"event_count":0,"findings":[]
        }),
    );
    for coverage in [
        last["result"]["coverage"].clone(),
        json!({}),
        json!({"source":"kernel","from":"2026-01-04T00:00:00Z","to":"2026-01-07T00:00:00Z"}),
    ] {
        last["result"]["coverage"] = coverage;
        let (j, md) = compare_samples(std::slice::from_ref(&first), std::slice::from_ref(&last));
        let d = &j["topics"]["diagnose"]["summary"];
        assert_eq!(d["event_count"]["before"], 6);
        assert_eq!(d["event_count"]["after"], 0);
        assert_eq!(d["event_count"]["delta"], Value::Null);
        assert_eq!(d["finding_changes"][0]["delta"], Value::Null);
        assert_eq!(j["guidance"]["not_comparable"][0]["kind"], "diagnose");
        assert!(md.contains("诊断时间范围"));
    }
    last["result"]["coverage"]["source"] = json!("system");
    last["result"]["issues"] = json!([
        "显卡信息不可用",
        "驱动仅取前 512 项",
        "时间线仅展示最近 64 条已识别事件"
    ]);
    last["result"]["coverage"]["issues"] = json!(["drivers_limit"]);
    last["result"]["coverage"]["truncated"] = json!(true);
    last["result"]["timeline_truncated"] = json!(true);
    last["result"]["driver_count"] = json!(512);
    let (j, _) = compare_samples(&[first], &[last]);
    let d = &j["topics"]["diagnose"]["summary"];
    assert_eq!(d["event_count"]["delta"], -6);
    assert_eq!(d["finding_changes"][0]["delta"], -6);
    assert!(d["driver_count"]["after"].is_null());
}

#[test]
fn disk_missing_fields_do_not_imply_recovery() {
    let before = [sample(
        1,
        "disk",
        json!({"volumes":[{"bytes":100,"free_bytes":5}],"disks":[{"health":"Warning"}],"smart_predict_failure":[false]}),
    )];
    for data in [
        json!({"issues":["health_unavailable"],"smart_predict_failure":[false]}),
        json!({"disks":[],"volumes":[{"bytes":100}],"smart_predict_failure":[false]}),
    ] {
        let (j, md) = compare_samples(&before, &[sample(1, "disk", data)]);
        let d = &j["topics"]["disk"]["summary"];
        assert_eq!(d["health_counts"]["before"]["warning"], 1);
        assert!(d["health_counts"]["after"]["warning"].is_null());
        assert!(d["low_space_volume_count"]["after"].is_null());
        assert!(d["low_space_volume_count"]["delta"].is_null());
        assert_eq!(d["smart_anomaly_count"]["after"], 0);
        assert_eq!(j["guidance"]["not_observed_in_after"], json!([]));
        assert!(md.contains("健康计数（H/W/U/Unk）：0/1/0/0 -> 数据不足"));
    }
}

#[test]
fn disk_space_evidence_is_independent_of_health() {
    let disk = |free| {
        sample(
            1,
            "disk",
            json!({"issues":["health_unavailable","smart_unavailable"],"volumes":[{"bytes":100,"free_bytes":free}]}),
        )
    };
    let (j, _) = compare_samples(&[disk(5)], &[disk(50)]);
    assert_eq!(j["guidance"]["not_observed_in_after"][0]["kind"], "disk");
    assert_eq!(
        j["topics"]["disk"]["summary"]["low_space_volume_count"]["delta"],
        -1
    );
}

#[test]
fn bugcheck_cap_requires_known_coverage() {
    let first = [sample(
        1,
        "crash",
        json!({"bugchecks":[],"minidump_count":0}),
    )];
    for flag in [Some(false), Some(true), None] {
        let row = sample(
            1,
            "crash",
            json!({"bugchecks":vec![json!({"code":278});16],
            "bugchecks_truncated":flag,"minidump_count":2}),
        );
        let (j, md) = compare_samples(&first, &[row]);
        let c = &j["topics"]["crash"]["summary"];
        assert_eq!(c["minidump_count"]["delta"], 2);
        if flag == Some(false) {
            assert_eq!(c["bugcheck_count"]["delta"], 16);
        } else {
            assert!(c["bugcheck_count"]["delta"].is_null());
            assert!(c["bugcheck_count"]["after"].is_null());
            assert!(md.contains("BugCheck 记录可能不完整"));
        }
    }
}
