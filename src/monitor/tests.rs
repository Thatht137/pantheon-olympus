use super::*;
use rusqlite::Connection;

fn synthetic(total: u64, busy: u64, start: u64) -> Frame {
    Frame {
        cpu: Cpu { total, busy },
        memory: Memory {
            total: 4 * GIB,
            available: GIB,
        },
        processes: vec![
            Process {
                pid: 20,
                name: "实验记录".into(),
                times: Some(Times { start, ticks: busy }),
                memory: Some(120 * MIB),
            },
            Process {
                pid: 11,
                name: "实验台".into(),
                times: Some(Times {
                    start: 1,
                    ticks: busy / 2,
                }),
                memory: Some(256 * MIB),
            },
            Process {
                pid: 32,
                name: "受限".into(),
                times: None,
                memory: None,
            },
        ],
    }
}

#[test]
fn rates_require_two_distinct_frames_and_the_same_process() {
    let mut sampler = Sampler::default();
    let first = sampler.render(synthetic(1000, 300, 5), "fixture", DEMO_TIME, false);
    assert!(first["cpu_percent"].is_null());
    assert_eq!(first["rows"][0]["pid"], 11);
    assert_eq!(first["memory_percent"], 75.0);
    let next = sampler.render(synthetic(1200, 360, 5), "fixture", DEMO_TIME, false);
    assert_eq!(next["cpu_percent"], 30.0);
    assert_eq!(next["rows"][0]["pid"], 20);
    assert_eq!(next["rows"][0]["cpu_percent"], 30.0);
    assert_eq!(next["rows"][1]["cpu_percent"], 15.0);
    assert!(next["rows"][2]["memory_bytes"].is_null());
    let reused = sampler.render(synthetic(1500, 480, 9), "fixture", DEMO_TIME, false);
    assert_eq!(reused["rows"][0]["pid"], 11);
    assert!(reused["rows"][1]["cpu_percent"].is_null());
    let same = sampler.render(synthetic(1500, 480, 9), "fixture", DEMO_TIME, false);
    assert!(same["cpu_percent"].is_null());
}

#[test]
fn demo_is_fixed_and_discarded_on_switch() -> Result<()> {
    let db = Connection::open_in_memory()?;
    db.execute_batch(
        "CREATE TABLE settings (key TEXT,value TEXT);
        INSERT INTO settings VALUES('mode','demo');",
    )?;
    let mut sampler = Sampler::default();
    sampler.render(synthetic(100, 90, 1), "private", DEMO_TIME, false);
    let demo = sampler.sample(true)?;
    assert_eq!(demo, sampler.sample(true)?);
    assert_eq!(demo["cpu_percent"], 18.0);
    assert_eq!(demo["rows"][0]["name"], "星桥仿真实验");
    assert!(sampler.previous.is_none());
    for value in [demo, devices(true)?, repositories(&db)?] {
        assert_eq!(value["source"], DEMO_SOURCE);
        assert_eq!(value["updated_at"], DEMO_TIME);
        assert_eq!(value["demo"], true);
        assert!(!value.to_string().contains("private"));
    }
    Ok(())
}

#[test]
fn labels_do_not_embed_terminal_controls() {
    assert_eq!(label("可见\u{1b}\n\r\u{202e}标题"), "可见标题");
}
