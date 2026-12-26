use anyhow::{ensure, Result};
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};
use uuid::Uuid;

fn certificate() -> Vec<u8> {
    // 24 位位图，无字体和外部资源依赖
    let (w, h) = (840usize, 480usize);
    let mut bytes = vec![0u8; 54 + w * h * 3];
    bytes[..2].copy_from_slice(b"BM");
    for (offset, value) in [
        (2, bytes.len()),
        (10, 54),
        (14, 40),
        (18, w),
        (22, h),
        (26, 1),
        (28, 24),
        (34, 3 * w * h),
    ] {
        bytes[offset..offset + 4].copy_from_slice(&(value as u32).to_le_bytes());
    }
    let mut rect = |x: usize, y: usize, a: usize, b: usize, rgb: [u8; 3]| {
        for j in y..y + b {
            for i in x..x + a {
                let pos = 54 + ((h - 1 - j) * w + i) * 3;
                bytes[pos..pos + 3].copy_from_slice(&[rgb[2], rgb[1], rgb[0]]);
            }
        }
    };
    let gold = [212, 170, 98];
    let light = [220, 229, 239];
    let dark = [11, 15, 20];
    rect(0, 0, w, h, dark);
    for inset in [18, 24] {
        rect(inset, inset, w - inset * 2, h - inset * 2, gold);
        rect(
            inset + 2,
            inset + 2,
            w - inset * 2 - 4,
            h - inset * 2 - 4,
            dark,
        );
    }
    let mut label = |x: usize, y: usize, s: usize, text: &str, color| {
        for (i, c) in text.chars().enumerate() {
            let rows = match c {
                'S' => [31, 16, 16, 31, 1, 1, 31],
                'T' => [31, 4, 4, 4, 4, 4, 4],
                'A' => [14, 17, 17, 31, 17, 17, 17],
                'R' => [30, 17, 17, 30, 20, 18, 17],
                'B' => [30, 17, 17, 30, 17, 17, 30],
                'I' => [31, 4, 4, 4, 4, 4, 31],
                'D' => [30, 17, 17, 17, 17, 17, 30],
                'G' => [15, 16, 16, 23, 17, 17, 15],
                'E' => [31, 16, 16, 30, 16, 16, 31],
                'M' => [17, 27, 21, 21, 17, 17, 17],
                'O' | '0' => [14, 17, 17, 17, 17, 17, 14],
                'N' => [17, 25, 25, 21, 19, 19, 17],
                'L' => [16, 16, 16, 16, 16, 16, 31],
                '2' => [14, 17, 1, 2, 4, 8, 31],
                '5' => [31, 16, 16, 30, 1, 1, 30],
                '1' => [4, 12, 4, 4, 4, 4, 14],
                _ => [0; 7],
            };
            for (j, row) in rows.iter().enumerate() {
                for k in 0..5 {
                    if row & (16 >> k) != 0 {
                        rect(x + (6 * i + k) * s, y + j * s, s, s, color);
                    }
                }
            }
        }
    };
    label(310, 68, 4, "DEMO  001", gold);
    label(66, 138, 12, "STARBRIDGE", light);
    label(129, 262, 7, "NATIONAL  GOLD", gold);
    label(328, 352, 8, "2025", light);
    bytes
}

fn id() -> String {
    Uuid::new_v4().to_string()
}

pub fn seed(db: &Connection, dir: &Path) -> Result<()> {
    let root = id();
    db.execute(
        "INSERT INTO roots(id,path,state) VALUES(?,'demo','ready')",
        [&root],
    )?;
    let folder = dir.join("demo");
    if !folder.try_exists()? {
        fs::create_dir(&folder)?;
    }
    crate::db::safe_path(&folder)?;
    let (award, project, other, idea, experiment, platform, photo, note) =
        (id(), id(), id(), id(), id(), id(), id(), id());
    for (key, kind, title, summary, status) in [
        (
            &award,
            "award",
            "星桥挑战赛全国金奖",
            "证书编号 001",
            "completed",
        ),
        (
            &project,
            "project",
            "光桥测距仪",
            "星桥参赛作品。短脉冲光源与计时电路。",
            "completed",
        ),
        (
            &other,
            "award",
            "远帆工程奖",
            "年份有两种说法，尚无原始证书。",
            "completed",
        ),
        (
            &idea,
            "idea",
            "弱光脉冲能否分辨两次回波？",
            "假设：提高采样带宽可以分离相邻反射峰。",
            "incubating",
        ),
        (
            &experiment,
            "experiment",
            "双回波实验首次尝试",
            "曾因缺少高带宽示波器搁置，原始失败记录保留。",
            "paused",
        ),
        (
            &platform,
            "project",
            "青岚光学台",
            "新平台配有示波器。是否满足带宽要求仍待验证。",
            "active",
        ),
        (&photo, "file", "001.bmp", "", "active"),
        (&note, "file", "notes.txt", "", "active"),
    ] {
        db.execute(
            "INSERT INTO records(id,kind,title,summary,status,privacy) VALUES(?,?,?,?,?,'demo')",
            params![key, kind, title, summary, status],
        )?;
    }
    let body="观测：两次回波重叠，未能分离。\n限制：缺少高带宽示波器。\n下一步：核对新平台的带宽和采样率。";
    for (fid, name, content, media, state, text, owner) in [
        (
            &photo,
            "001.bmp",
            certificate(),
            "image/bmp",
            "unindexed",
            "",
            &award,
        ),
        (
            &note,
            "notes.txt",
            body.as_bytes().to_vec(),
            "text/plain",
            "indexed",
            body,
            &experiment,
        ),
    ] {
        let p = folder.join(name);
        crate::db::safe_path(&p)?;
        if p.try_exists()? {
            ensure!(
                fs::metadata(&p)?.len() == content.len() as u64 && fs::read(&p)? == content,
                "演示文件冲突"
            );
        } else {
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&p)?
                .write_all(&content)?;
        }
        db.execute(
            "INSERT INTO files VALUES(?,?,?,?,?,?)",
            params![
                fid,
                format!("{:x}", Sha256::digest(&content)),
                content.len(),
                media,
                state,
                text
            ],
        )?;
        db.execute(
            "INSERT INTO locations(file_id,path,root_id) VALUES(?,?,?)",
            params![fid, format!("demo/{name}"), root],
        )?;
        db.execute(
            "INSERT INTO record_files VALUES(?,?),(?,?)",
            params![fid, fid, owner, fid],
        )?;
    }
    for (rid, tag) in [
        (&award, "竞赛"),
        (&project, "光学"),
        (&idea, "弱光"),
        (&experiment, "弱光"),
        (&platform, "光学"),
    ] {
        db.execute("INSERT INTO tags VALUES(?,?)", [rid, tag])?;
    }
    db.execute(
        "INSERT INTO aliases VALUES(?,'星桥'),(?,'SB25'),(?,'双峰')",
        [&award, &award, &experiment],
    )?;
    let year = id();
    for (eid, rid, field, value, file, locator, state) in [
        (
            id(),
            &award,
            "level",
            "国家级",
            Some(&photo),
            "图像下半部 NATIONAL GOLD",
            "verified",
        ),
        (
            year.clone(),
            &award,
            "year",
            "2025",
            Some(&photo),
            "图像底部",
            "verified",
        ),
        (
            id(),
            &award,
            "contribution",
            "队友小岚制作光路，小舟调试计时电路。",
            None,
            "赛后分工手记",
            "verified",
        ),
        (id(), &other, "level", "国家级", None, "个人回忆", "pending"),
        (id(), &other, "year", "2023", None, "纸本记录", "pending"),
        (id(), &other, "year", "2024", None, "个人回忆", "pending"),
        (
            id(),
            &experiment,
            "observation",
            "两次回波重叠",
            Some(&note),
            "第 1 段",
            "verified",
        ),
        (
            id(),
            &experiment,
            "equipment",
            "缺少高带宽示波器",
            Some(&note),
            "第 2 段",
            "verified",
        ),
    ] {
        db.execute(
            "INSERT INTO evidence VALUES(?,?,?,?,?,?,'manual',?)",
            params![eid, rid, field, value, file, locator, state],
        )?;
    }
    for (rid, kind, date, source) in [
        (&award, "award", Some("2025"), Some(&year)),
        (&other, "award", None, None),
        (&experiment, "paused", Some("2022"), None),
        (&idea, "idea", Some("2021"), None),
        (&platform, "active", Some("2026"), None),
        (&project, "completed", Some("2025"), None),
    ] {
        db.execute(
            "INSERT INTO events VALUES(?,?,?,?,?,?)",
            params![
                id(),
                rid,
                kind,
                date,
                if date.is_some() { "year" } else { "unknown" },
                source
            ],
        )?;
    }
    for (a, r, b) in [
        (&project, "获得", &award),
        (&idea, "启发", &experiment),
        (&experiment, "可复查设备", &platform),
        (&experiment, "使用原型", &project),
    ] {
        db.execute("INSERT INTO links VALUES(?,?,?,'manual',1)", [a, r, b])?;
    }
    Ok(())
}
