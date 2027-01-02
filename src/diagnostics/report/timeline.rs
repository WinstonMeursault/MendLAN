//! Align existing, filtered records. Rendering never initiates an event query.
use super::{Format, invalid, timestamp, utc};
use crate::diagnostics::monitor;
use serde_json::{Value, json};
use std::io;
use time::{Duration, OffsetDateTime};

const METRICS: [(&str, &str, f64); 7] = [
    ("cpu_percent", "CPU       %", 1.0),
    ("memory_used_bytes", "内存    GiB", 1073741824.0),
    ("disk_mb_per_second", "磁盘   MB/s", 1.0),
    ("gpu_percent", "GPU       %", 1.0),
    ("vram_used_bytes", "显存    GiB", 1073741824.0),
    ("gpu_temp_c", "GPU 温度 °C", 1.0),
    ("gpu_power_w", "GPU 功耗  W", 1.0),
];

pub(super) struct Marker {
    pub(super) at: OffsetDateTime,
    pub(super) source: Value,
    pub(super) id: u64,
    pub(super) level: Option<u64>,
    pub(super) task: u8,
}

pub(super) fn markers(
    list: &mut Vec<Marker>,
    task: u8,
    rows: &Value,
    time_key: &str,
) -> io::Result<()> {
    for row in rows.as_array().into_iter().flatten().take(64) {
        let (Some(date), Some(id)) = (row[time_key].as_str(), row["id"].as_u64()) else {
            continue;
        };
        let at = timestamp(date)?;
        let source = super::case::facts(&json!({"source":row["source"]}), 0)?;
        list.push(Marker {
            at,
            level: row["level"].as_u64(),
            source: source["source"].clone(),
            id,
            task,
        });
    }
    Ok(())
}

pub(super) fn build(data: &Value, markers: &[Marker]) -> io::Result<Value> {
    let start = timestamp(data["start_utc"].as_str().ok_or_else(invalid)?)?;
    let step = data["interval"].as_i64().ok_or_else(invalid)?;
    let samples = data["samples"].as_array().ok_or_else(invalid)?;
    let end = start
        .checked_add(Duration::seconds(samples.len() as i64 * step))
        .ok_or_else(invalid)?;
    let mut metrics = json!({});
    let mut gaps = Vec::new();
    let mut cost = 0u64;
    for (i, sample) in samples.iter().enumerate() {
        cost += sample["cost_ms"].as_u64().ok_or_else(invalid)?;
        if METRICS.iter().all(|(key, _, _)| sample[key].is_null()) {
            gaps.push(i)
        }
    }
    for (key, _, _) in METRICS {
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        let mut peak = None;
        let mut missing = 0;
        for row in samples {
            if let Some(value) = row[key].as_f64() {
                low = low.min(value);
                if value > high {
                    high = value;
                    peak = Some(row);
                }
            } else {
                missing += 1
            }
        }
        let Some(row) = peak else {
            metrics[key] = json!({"missing":missing});
            continue;
        };
        let at = start
            .checked_add(Duration::milliseconds(
                row["offset_ms"].as_i64().ok_or_else(invalid)?,
            ))
            .ok_or_else(invalid)?;
        let chart: String = samples
            .iter()
            .map(|s| {
                let Some(v) = s[key].as_f64() else {
                    return '×';
                };
                let bin = if high > low {
                    ((v - low) / (high - low) * 7.).round() as u32
                } else {
                    0
                };
                char::from_u32(0x2581 + bin.min(7)).unwrap()
            })
            .collect();
        metrics[key] =
            json!({"chart":chart,"min":low,"max":high,"peak_utc":utc(at)?,"missing":missing});
    }
    let mut events = vec![];
    let mut marks = vec!['─'; samples.len()];
    let mut total = 0;
    for marker in markers.iter().filter(|m| m.at >= start && m.at < end) {
        let slot = ((marker.at - start).whole_seconds() / step) as usize;
        marks[slot] = '◆';
        total += 1;
        if events.len() < 64 {
            events.push(json!({"slot":slot,"task":marker.task,"utc":utc(marker.at)?,"source":marker.source,"id":marker.id}));
        }
    }
    Ok(
        json!({"start_utc":utc(start)?,"end_utc":utc(end)?,"interval":step,"metrics":metrics,"gap_slots":gaps,
        "cost_ms":cost,"events":events,"event_chart":marks.into_iter().collect::<String>(),"event_count":total,"events_truncated":total>64}),
    )
}

pub(super) fn markdown(data: &Value, timeline: &Value) {
    let text = |key: &str| timeline[key].as_str().unwrap_or_default();
    println!(
        "\n### 性能趋势\n\n{} 至 {}，每格 {} 秒。采集累计用时 {} ms，包含计数器等待时间。",
        text("start_utc"),
        text("end_utc"),
        timeline["interval"],
        timeline["cost_ms"]
    );
    println!(
        "\n每行按自身最小值至最大值缩放。× 表示缺测，◆ 表示该时段有事件记录。时间重合不能证明因果关系。\n\n```text"
    );
    for (key, label, scale) in METRICS {
        let m = &timeline["metrics"][key];
        if let Some(chart) = m["chart"].as_str() {
            println!(
                "{label}  {chart}  {:.2} – {:.2}  峰值 {}",
                m["min"].as_f64().unwrap() / scale,
                m["max"].as_f64().unwrap() / scale,
                m["peak_utc"].as_str().unwrap()
            );
        } else {
            println!("{label}  无可用数据");
        }
    }
    println!("事件         {}\n```", text("event_chart"));
    for (i, row) in data["samples"].as_array().unwrap().iter().enumerate() {
        if let Some(reason) = row["issue"].as_str() {
            println!("- 第 {} 格采集受限  `{reason}`", i + 1)
        }
    }
    for event in timeline["events"].as_array().unwrap() {
        println!(
            "- 第 {} 格  {}  {} #{}  来自任务 {}",
            event["slot"].as_u64().unwrap() + 1,
            event["utc"].as_str().unwrap(),
            event["source"].as_str().unwrap_or("other"),
            event["id"],
            event["task"]
        );
    }
    if timeline["event_count"] == 0 {
        println!("\n本次输入没有可对齐的事件记录。监控不会自动查询日志。");
    }
    if timeline["events_truncated"] == true {
        println!("事件列表只显示前 64 条。")
    }
    if data["platform"] == "macos" {
        println!("\n磁盘吞吐仅覆盖首盘，内存估算包含缓存。");
    }
    if data["gpu_provider"] == "amdgpu" {
        println!("\n集成显卡的功耗可能包含 CPU。");
    }
}

pub(super) fn standalone(data: &Value, format: Format) -> io::Result<()> {
    let data = monitor::checked(data).map_err(|_| invalid())?;
    let timeline = build(&data, &[])?;
    match format {
        Format::Summary => println!(
            "{}",
            json!({"monitor":data,"performance_timeline":timeline})
        ),
        Format::Markdown => markdown(&data, &timeline),
    }
    Ok(())
}
