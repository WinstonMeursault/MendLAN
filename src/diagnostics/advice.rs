//! Recompute guidance from bounded observations. Never trust prose in an imported file.
use serde_json::{Value, json};

pub(super) const LOW_SPACE: &str = "至少一个卷剩余空间不足 10%";

fn entries(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn low_space(row: &Value) -> bool {
    let bytes = row["bytes"]
        .as_u64()
        .or_else(|| row["system_volume_bytes"].as_u64());
    matches!((bytes,row["free_bytes"].as_u64()),(Some(n),Some(f)) if n>0 && f.saturating_mul(10)<n)
}

fn reduced(row: &Value) -> bool {
    ["mwh", "mah", "uwh", "uah"].iter().any(|unit| {
        let design = row[format!("design_{unit}")].as_u64();
        let full = row[format!("full_{unit}")].as_u64();
        matches!((design,full),(Some(d),Some(f)) if d>0 && f>0 && (f as u128)*5<(d as u128)*4)
    })
}

pub(crate) fn assess(kind: &str, r: &Value) -> Vec<Value> {
    let mut notes = vec![];
    let mut add = |observation: &str, hypothesis: &str, suggestion: &str| {
        notes.push(
            json!({"observation":observation,"hypothesis":hypothesis,"suggestion":suggestion}),
        );
    };
    let signal = |source: &str, id: u64| {
        entries(&r["findings"])
            .chain(entries(&r["events"]))
            .any(|e| e["source"] == source && e["id"] == id)
    };
    match kind {
        "diagnose" => {
            if signal("Kernel-Power", 41) || signal("EventLog", 6008) {
                add(
                    "记录到异常关机标记",
                    "可能有掉电、强制关机或系统崩溃",
                    "核对机主描述、错误检查码和标记之前的事件，勿以重启记录时间代替故障时间。",
                );
            }
            if signal("Display", 4101) || signal("nvlddmkm", 153) {
                add(
                    "出现显示驱动恢复或显卡驱动事件",
                    "图形驱动或负载可能与症状相关",
                    "对照黑屏时间、驱动版本和当时的应用负载。",
                );
            }
            if [7, 51, 153].iter().any(|id| signal("Disk", *id)) {
                add(
                    "出现磁盘读写或重试事件",
                    "存储设备或连接可能不稳定",
                    "先确认备份，再核对对应磁盘健康状态。",
                );
            }
        }
        "crash"
            if entries(&r["bugchecks"]).next().is_some()
                || r["minidump_count"].as_u64().is_some_and(|v| v > 0)
                || r["memory_dump_present"] == true
                || r["count"].as_u64().is_some_and(|v| v > 0) =>
        {
            add(
                "存在错误检查记录或崩溃文件",
                "可能发生过系统或应用异常，未必对应本次故障",
                "按记录时间和错误码核对，文件修改时间仅作参考。",
            );
        }
        "drivers"
            if entries(&r["problems"])
                .any(|x| x["class"] == "DISPLAY" && x["code"].as_u64().is_some_and(|v| v > 0)) =>
        {
            add(
                "显示设备报告非零问题代码",
                "显卡或驱动可能未正常初始化",
                "在设备管理器中核对问题代码与驱动变更时间。",
            );
        }
        "disk" => {
            if r["smart_status"] == "Failing"
                || entries(&r["smart_predict_failure"]).any(|x| x == true)
                || entries(&r["disks"]).any(|x| {
                    x["health"] == "Unhealthy"
                        || x["health"] == "Warning"
                        || x["wear_percent"].as_u64().is_some_and(|n| n >= 100)
                        || [
                            "critical_warning",
                            "media_errors",
                            "read_errors_uncorrected",
                            "write_errors_uncorrected",
                        ]
                        .iter()
                        .any(|key| x[key].as_u64().is_some_and(|n| n > 0))
                })
            {
                add(
                    "存储健康、磨损或错误计数出现异常",
                    "可能存在存储故障风险",
                    "先确认重要数据已备份，再按本次快照的磁盘编号核查，勿按数组顺序匹配。",
                );
            }
            if low_space(r) || entries(&r["volumes"]).any(low_space) {
                add(
                    LOW_SPACE,
                    "空间压力可能影响更新和临时文件",
                    "核对受影响的卷及可用字节数，清理前确认数据归属。",
                );
            }
        }
        "battery" if reduced(r) || entries(&r["batteries"]).any(reduced) => {
            add(
                "同一电池的满充容量低于设计容量的 80%",
                "可能存在容量衰减或校准偏差",
                "结合循环次数及实际续航复查，阈值仅供筛查。",
            );
        }
        "performance" => {
            if r["cpu_percent"]
                .as_f64()
                .is_some_and(|p| (90.0..=100.0).contains(&p))
            {
                add(
                    "单次 CPU 采样达到 90%",
                    "持续高负载可能导致卡顿",
                    "在症状出现时重复采样，核对占用较高的应用。",
                );
            }
            if let (Some(n), Some(f)) = (
                r["total_memory_bytes"].as_u64(),
                r["available_memory_bytes"].as_u64(),
            ) && f.saturating_mul(10) < n
            {
                add(
                    "可用内存低于总量的 10%",
                    "可能存在内存压力",
                    "在相同负载下复查可用内存和交换空间。",
                );
            }
        }
        "network" => {
            if r["ipv4_count"] == 0 && r["ipv6_count"] == 0 {
                add(
                    "未发现非回环主机地址",
                    "网络接口可能未连接或仍在获取地址",
                    "检查网线或热点连接，等待地址分配后复查。",
                );
            } else if let (Some(v4), Some(v6)) =
                (r["ipv4_count"].as_u64(), r["ipv6_count"].as_u64())
                && r["link_local_ipv4_count"] == v4
                && r["link_local_ipv6_count"] == v6
            {
                add(
                    "仅发现链路本地地址",
                    "通信范围可能局限于同一链路",
                    "确认是否预期使用本地链路，再核对 DHCP、IPv6 路由通告或静态配置。",
                );
            }
            let missing_gateway = if r.get("ipv4_count").is_some()
                || r.get("ipv4_gateway_configured").is_some()
                || r.get("ipv6_gateway_configured").is_some()
            {
                r["ipv4_gateway_configured"] == false && r["ipv6_gateway_configured"] == false
            } else {
                r["gateway_configured"] == false
            };
            if missing_gateway {
                add(
                    "未发现默认网关",
                    "当前配置可能仅支持本地网络",
                    "核对热点、路由和 DHCP 设置。",
                );
            }
            if r["dns_configured"] == false {
                add(
                    "未发现 DNS 配置",
                    "域名解析可能受限",
                    "核对自动获取和手动设置，配置检查无法验证实际连通性。",
                );
            }
        }
        "logs"
            if r["query"]["channel"] == "application"
                && (signal("Application Error", 1000)
                    || signal("Application Hang", 1002)
                    || signal("Windows Error Reporting", 1001)) =>
        {
            add(
                "应用通道存在错误、无响应或错误报告事件",
                "可能出现应用崩溃或挂起",
                "对照应用退出时间及版本，索引不能确认具体应用。",
            );
        }
        _ => (),
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn network_respects_partial_and_ipv6_only_snapshots() {
        for v6 in [json!(true), Value::Null] {
            assert!(assess("network",&json!({"gateway_configured":false,"ipv4_gateway_configured":false,"ipv6_gateway_configured":v6,"ipv4_count":0,"ipv6_count":1,"link_local_ipv6_count":0})).is_empty());
        }
        assert_eq!(assess("network",&json!({"ipv4_count":1,"link_local_ipv4_count":1,"ipv6_count":0,"link_local_ipv6_count":0})).len(),1);
        assert!(assess("network",&json!({"ipv4_count":2,"link_local_ipv4_count":1,"ipv6_count":0,"link_local_ipv6_count":0})).is_empty());
    }

    #[test]
    fn symptom_evidence_and_negative_controls() {
        for (kind, value) in [
            ("crash", json!({"bugchecks":[{"code":1}]})),
            (
                "diagnose",
                json!({"findings":[{"source":"Display","id":4101}]}),
            ),
            ("performance", json!({"cpu_percent":94})),
            (
                "battery",
                json!({"batteries":[{"design_mwh":100,"full_mwh":69}]}),
            ),
            ("disk", json!({"smart_predict_failure":[true]})),
            ("network", json!({"dns_configured":false})),
            (
                "logs",
                json!({"query":{"channel":"application"},"events":[{"source":"Application Error","id":1000}]}),
            ),
        ] {
            assert_eq!(assess(kind, &value).len(), 1);
            assert!(assess(kind, &json!({"issue":"no_data"})).is_empty());
        }
        assert!(assess("battery", &json!({"design_mwh":[100],"full_mwh":[10]})).is_empty());
        assert!(
            assess(
                "logs",
                &json!({"query":{"channel":"application"},"events":[{"source":"other","id":1000}]})
            )
            .is_empty()
        );
    }
}
