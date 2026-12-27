use crate::{
    catalog::{self, rows},
    db, files, workspace as ws,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};
use uuid::Uuid;

mod library;
mod review;
mod showcase;
#[cfg(test)]
pub(crate) mod tests;
pub use library::{branches, children, inspect, link_file};
pub use review::{apply, check, decision, queue, reverse, undo};
pub use showcase::{collect, exhibits, export_text, feature, summary, write_export};

fn field<'a>(r: &'a Value, k: &str) -> &'a str {
    r[k].as_str().unwrap_or("")
}
fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
fn require_local(db: &Connection) -> Result<()> {
    ensure!(!db::is_demo(db), "演示只读");
    Ok(())
}
pub fn label(k: &str) -> &str {
    match k {
        "level" => "级别",
        "grade" | "prize" => "等级",
        "year" => "年份",
        "role" => "角色",
        "contribution" => "贡献",
        "stage" => "阶段",
        "title" => "名称",
        _ => k,
    }
}

fn fields(line: &str) -> BTreeMap<&'static str, String> {
    let mut values = BTreeMap::new();
    for (key, terms) in [
        (
            "level",
            &["国家级", "全国级", "省级", "市级", "校级", "院级"][..],
        ),
        (
            "grade",
            &[
                "特等奖",
                "一等奖",
                "二等奖",
                "三等奖",
                "金奖",
                "银奖",
                "铜奖",
                "优秀奖",
            ][..],
        ),
    ] {
        let found = terms
            .iter()
            .filter(|v| line.contains(**v))
            .collect::<Vec<_>>();
        if found.len() == 1 {
            values.insert(key, found[0].to_string());
        }
    }
    if !values.contains_key("level") && (line.contains("全国") || line.contains("国奖")) {
        values.insert("level", "国家级".into());
    }
    if values.is_empty() {
        return values;
    }
    let mut dates = line
        .split(|c: char| !c.is_ascii_digit())
        .filter(|v| v.len() == 4 && v.parse::<u16>().is_ok_and(|y| (1800..=2200).contains(&y)));
    if let Some(year) = dates.next() {
        if dates.next().is_none() {
            values.insert("year", year.into());
        }
    }
    for part in line.split(['|', '，', ',', '；', ';', '\t']) {
        let Some((k, v)) = part.split_once([':', '：', '=']) else {
            continue;
        };
        if v.trim().is_empty() || v.chars().count() > 180 {
            continue;
        }
        match k.trim() {
            "贡献" | "分工" => {
                values.insert("contribution", v.trim().into());
            }
            "角色" => {
                values.insert("role", v.trim().into());
            }
            "赛事" | "竞赛" | "奖项" => {
                values.insert("title", v.trim().into());
            }
            _ => {}
        }
    }
    values
}

fn match_record(db: &Connection, line: &str, year: &str) -> Result<Option<String>> {
    let hits=rows(db,"SELECT DISTINCT r.id FROM records r WHERE r.kind='award' AND r.status!='archived'
        AND (instr(lower(?1),lower(r.title)) OR EXISTS (SELECT 1 FROM aliases a WHERE a.record_id=r.id AND instr(lower(?1),lower(a.alias))))
        AND (?2='' OR NOT EXISTS(SELECT 1 FROM events e WHERE e.record_id=r.id AND e.date_value IS NOT NULL)
          OR EXISTS(SELECT 1 FROM events e WHERE e.record_id=r.id AND substr(e.date_value,1,4)=?2)) LIMIT 2",[line,year])?;
    Ok((hits.len() == 1).then(|| field(&hits[0], "id").to_owned()))
}

fn prior(db: &Connection, subject: &str, name: &str) -> Result<String> {
    Ok(db.query_row("SELECT coalesce(group_concat(value,' / '),'') FROM (SELECT DISTINCT value FROM evidence WHERE record_id=? AND field=? ORDER BY value)",
        [subject,name],|r|r.get(0))?)
}

pub fn observe(db: &Connection, file: &str, path: &Path, body: &str) -> Result<()> {
    if body.is_empty()
        || !["奖", "国家级", "全国级", "省级", "校级", "院级", "市级"]
            .iter()
            .any(|s| body.contains(s))
    {
        return Ok(());
    }
    let hash = digest(body);
    let file_name = path.file_stem().unwrap_or_default().to_string_lossy();
    for (line_no, line) in body.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.len() > 2400 {
            continue;
        }
        let mut values = fields(line);
        if values.is_empty() {
            continue;
        }
        let subject = match_record(
            db,
            line,
            values.get("year").map(String::as_str).unwrap_or(""),
        )?;
        if subject.is_none()
            && !values.contains_key("title")
            && !["奖", "公示", "名单", "证书", "竞赛"]
                .iter()
                .any(|t| file_name.contains(t))
        {
            continue;
        }
        let explicit = values.remove("title");
        let title = subject
            .as_ref()
            .map(|id| {
                db.query_row("SELECT title FROM records WHERE id=?", [id], |r| {
                    r.get::<_, String>(0)
                })
            })
            .transpose()?
            .or(explicit)
            .unwrap_or_else(|| line.chars().take(60).collect());
        let id = format!("case:{}", Uuid::new_v4());
        let locator = format!("{} 第 {} 行", file_name, line_no + 1);
        let changed=db.execute("INSERT OR IGNORE INTO material_groups(id,source,fingerprint,locator,snippet,title,subject,rule,kind)
            VALUES(?,?,?,?,?,?,?,'award-line/1','award')",
            params![id,file,hash,locator,line,title,subject])?;
        if changed == 0 {
            continue;
        }
        for (name, val) in values {
            let old = prior(db, subject.as_deref().unwrap_or(""), name)?;
            db.execute(
                "INSERT INTO material_fields VALUES(?,?,?,?)",
                params![id, name, val, old],
            )?;
        }
        db.execute("INSERT INTO material_files VALUES(?,?)", [&id, file])?;
    }
    Ok(())
}

pub fn bind_sources(db: &Connection, root: &str) -> Result<()> {
    let active=rows(db,"SELECT DISTINCT g.id,g.snippet,l.path FROM material_groups g JOIN locations l ON l.file_id=g.source
        WHERE l.root_id=? AND l.state='available' AND g.state='open'",[root])?;
    for group in active {
        let Some(folder) = Path::new(field(&group, "path")).parent() else {
            continue;
        };
        let line = field(&group, "snippet").to_lowercase();
        for token in line.split([
            ' ', '\t', ':', '：', '=', '|', '，', ',', '；', ';', '、', '(', ')', '（', '）', '「',
            '」', '"',
        ]) {
            if !token.contains('.')
                || token.contains(['\\', '/'])
                || !matches!(
                    Path::new(token).extension().and_then(|s| s.to_str()),
                    Some("png" | "jpg" | "jpeg" | "bmp" | "pdf" | "webp")
                )
            {
                continue;
            }
            let path = folder.join(token);
            db.execute(
                "INSERT OR IGNORE INTO material_files SELECT ?1,l.file_id FROM locations l
                WHERE root_id=?2 AND path=?3 COLLATE NOCASE AND state='available'",
                params![group["id"].as_str(), root, path.to_str()],
            )?;
        }
    }
    Ok(())
}

pub fn matches(db: &Connection, words: &str) -> Result<Vec<Value>> {
    let mut cases = review::proposals(db, false)?;
    cases.retain(|r| {
        if r["case"] != 1 {
            return false;
        }
        let text = format!(
            "{} {} {} {}",
            field(r, "title"),
            field(r, "snippet"),
            field(r, "files"),
            field(r, "subject")
        )
        .to_lowercase();
        words.split_whitespace().all(|s| match s {
            "国奖" => text.contains("国家级") || text.contains("全国") || text.contains(s),
            "type:award" => true,
            s if s.starts_with("year:") => text.contains(&s[5..]),
            _ => text.contains(&s.to_lowercase()),
        })
    });
    for group in &mut cases {
        if db
            .prepare(
                "SELECT 1 FROM material_files a JOIN files f ON f.id=a.file_id
            WHERE a.group_id=? AND a.file_id!=? AND f.extraction_state!='indexed'",
            )?
            .exists([field(group, "id"), field(group, "source")])?
        {
            group["reason"] = json!(format!("文件名未识别，来自{}", field(group, "locator")));
        }
    }
    Ok(cases)
}
