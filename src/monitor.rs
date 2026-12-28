use std::collections::HashMap;

use anyhow::Result;
use chrono::{SecondsFormat, Utc};
use serde::Serialize;
use serde_json::{json, Value};

mod git;
#[cfg(target_os = "linux")]
mod linux;
pub mod pulse;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

pub use git::{approved_repositories, cached_repositories, remember_repositories, repositories};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = MIB * 1024;
const DEMO_TIME: &str = "2025-12-31T12:00:00Z";
const DEMO_SOURCE: &str = "演示数据";

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn label(value: &str) -> String {
    value
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take(256)
        .collect()
}

fn size(bytes: u64) -> String {
    if bytes >= GIB {
        format!("{:.1} GiB", bytes as f64 / GIB as f64)
    } else {
        format!("{:.1} MiB", bytes as f64 / MIB as f64)
    }
}

fn percent(delta: u64, total: u64) -> Option<f64> {
    (total > 0).then(|| (delta.min(total) as f64 * 1000.0 / total as f64).round() / 10.0)
}

#[derive(Clone, Copy)]
struct Cpu {
    total: u64,
    busy: u64,
}

#[derive(Clone, Copy)]
struct Memory {
    total: u64,
    available: u64,
}

impl Memory {
    fn used(self) -> u64 {
        self.total.saturating_sub(self.available)
    }
}

#[derive(Clone, Copy)]
struct Times {
    start: u64,
    ticks: u64,
}

struct Process {
    pid: u32,
    name: String,
    times: Option<Times>,
    memory: Option<u64>,
}

struct Frame {
    cpu: Cpu,
    memory: Memory,
    processes: Vec<Process>,
}

struct Baseline {
    cpu: Cpu,
    times: HashMap<u32, Times>,
}

#[derive(Default)]
pub struct Sampler {
    previous: Option<Baseline>,
}

impl Sampler {
    pub fn sample(&mut self, demo: bool) -> Result<Value> {
        if demo {
            self.previous = None;
            return Ok(demo_processes());
        }
        let frame = platform::frame()?;
        Ok(self.render(frame, platform::PROCESS_SOURCE, &now(), false))
    }

    fn render(&mut self, frame: Frame, source: &str, updated_at: &str, demo: bool) -> Value {
        let previous = self.previous.as_ref();
        let elapsed = previous.and_then(|p| frame.cpu.total.checked_sub(p.cpu.total));
        let cpu = previous.and_then(|p| percent(frame.cpu.busy.checked_sub(p.cpu.busy)?, elapsed?));
        let mut times = HashMap::new();
        let mut processes: Vec<_> = frame
            .processes
            .into_iter()
            .map(|p| {
                let usage = p.times.and_then(|t| {
                    times.insert(p.pid, t);
                    // 同一 PID 可能已交给新进程。
                    let old = previous?
                        .times
                        .get(&p.pid)
                        .filter(|old| old.start == t.start)?;
                    percent(t.ticks.checked_sub(old.ticks)?, elapsed?)
                });
                (p, usage)
            })
            .collect();
        processes.sort_unstable_by(|(a, x), (b, y)| {
            y.unwrap_or(-1.0)
                .total_cmp(&x.unwrap_or(-1.0))
                .then_with(|| b.memory.cmp(&a.memory))
                .then_with(|| a.pid.cmp(&b.pid))
        });
        self.previous = Some(Baseline {
            cpu: frame.cpu,
            times,
        });
        let rows: Vec<_> = processes.into_iter().map(|(p,usage)| {
            let cpu_text = usage.map_or_else(|| "—".to_string(), |v|format!("{v:.1}%"));
            let memory_text = p.memory.map(size).unwrap_or_else(|| "—".into());
            let name = label(&p.name);
            json!({
                "title":name,"name":name,"pid":p.pid,"started":p.times.map(|t|t.start),"cpu_percent":usage,"memory_bytes":p.memory,
                "summary":format!("PID {}  {cpu_text}  {memory_text}",p.pid),
                "detail":[format!("PID {}",p.pid),format!("CPU {cpu_text}"),format!("驻留内存 {memory_text}")]
            })
        }).collect();
        let mem = frame.memory;
        json!({
            "source":source,"updated_at":updated_at,"demo":demo,
            "cpu_percent":cpu,"memory_percent":percent(mem.used(),mem.total),
            "memory_used_bytes":mem.used(),"memory_total_bytes":mem.total,
            "memory_available_bytes":mem.available,"process_count":rows.len(),"rows":rows
        })
    }
}

#[derive(Serialize)]
struct Disk {
    mount: String,
    total_bytes: u64,
    available_bytes: u64,
}

struct Hardware {
    model: String,
    cores: usize,
    memory: Memory,
    disks: Vec<Disk>,
}

pub fn devices(demo: bool) -> Result<Value> {
    let (hardware, source, updated_at) = if demo {
        (
            Hardware {
                model: "示例处理器".into(),
                cores: 4,
                memory: DEMO_MEMORY,
                disks: vec![Disk {
                    mount: "模拟卷".into(),
                    total_bytes: 128 * GIB,
                    available_bytes: 82 * GIB,
                }],
            },
            DEMO_SOURCE,
            DEMO_TIME.to_string(),
        )
    } else {
        (platform::hardware()?, platform::DEVICE_SOURCE, now())
    };
    let memory = hardware.memory;
    let model = label(&hardware.model);
    let mut rows = vec![
        json!({
            "title":"处理器","kind":"cpu","summary":format!("{} 个逻辑处理器",hardware.cores),
            "detail":[model,format!("逻辑处理器 {}",hardware.cores)]
        }),
        json!({
            "title":"内存","kind":"memory","summary":format!("可用 {}",size(memory.available)),
            "detail":[format!("总计 {}",size(memory.total)),format!("已用 {}",size(memory.used())),
                      format!("可用 {}",size(memory.available))]
        }),
    ];
    for disk in &hardware.disks {
        rows.push(json!({
            "title":disk.mount,"kind":"disk","summary":format!("可用 {}",size(disk.available_bytes)),
            "detail":[format!("总计 {}",size(disk.total_bytes)),format!("可用 {}",size(disk.available_bytes))]
        }));
    }
    Ok(json!({
        "source":source,"updated_at":updated_at,"demo":demo,"cpu_model":model,"logical_cpus":hardware.cores,
        "memory_total_bytes":memory.total,"memory_available_bytes":memory.available,
        "memory_used_bytes":memory.used(),"disks":hardware.disks,"rows":rows
    }))
}

const DEMO_MEMORY: Memory = Memory {
    total: 8 * GIB,
    available: 5 * GIB,
};

fn demo_processes() -> Value {
    let mut sampler = Sampler {
        previous: Some(Baseline {
            cpu: Cpu {
                total: 1000,
                busy: 200,
            },
            times: HashMap::from([
                (
                    3101,
                    Times {
                        start: 10,
                        ticks: 80,
                    },
                ),
                (
                    3102,
                    Times {
                        start: 20,
                        ticks: 40,
                    },
                ),
            ]),
        }),
    };
    let frame = Frame {
        cpu: Cpu {
            total: 2000,
            busy: 380,
        },
        memory: DEMO_MEMORY,
        processes: vec![
            Process {
                pid: 3101,
                name: "星桥仿真实验".into(),
                times: Some(Times {
                    start: 10,
                    ticks: 175,
                }),
                memory: Some(512 * MIB),
            },
            Process {
                pid: 3102,
                name: "星桥笔记".into(),
                times: Some(Times {
                    start: 20,
                    ticks: 85,
                }),
                memory: Some(96 * MIB),
            },
        ],
    };
    sampler.render(frame, DEMO_SOURCE, DEMO_TIME, true)
}

#[cfg(test)]
mod tests;
