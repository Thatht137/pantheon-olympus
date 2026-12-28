use super::*;
use sha2::{Digest, Sha256};
use std::path::Path;

pub fn evidence_scope(db: &Connection) -> Result<Vec<Value>> {
    rows(
        db,
        "SELECT r.id,r.path,(s.root_id IS NOT NULL) AS enabled FROM roots r
        LEFT JOIN review_sources s ON r.id=s.root_id ORDER BY r.path",
        [],
    )
}
pub fn toggle_scope(db: &Connection, expected: &Value) -> Result<()> {
    local(db)?;
    let tx = db.unchecked_transaction()?;
    ensure!(evidence_scope(&tx)?.contains(expected), "目录范围已变化");
    let id = field(expected, "id");
    if expected["enabled"] == 1 {
        tx.execute("DELETE FROM review_sources WHERE root_id=?", [id])?;
        tx.execute("UPDATE roots SET scan_token='' WHERE id=?", [id])?;
    } else {
        tx.execute("INSERT INTO review_sources(root_id) VALUES(?)", [id])?;
    }
    tx.commit()?;
    Ok(())
}

fn requirements(db: &Connection) -> Result<Vec<Value>> {
    let mut list=rows(db,"SELECT r.id,r.title,r.summary,q.blocker,q.required
        FROM records r LEFT JOIN questions q ON q.record_id=r.id
        WHERE r.status='paused' AND r.kind IN ('experiment','question','study','research','discovery','paper')",[])?;
    for q in &mut list {
        let mut items = vec![
            field(q, "blocker").to_owned(),
            field(q, "required").to_owned(),
        ];
        let facts=rows(db,"SELECT field,value FROM evidence WHERE record_id=? AND (origin='manual' OR review_state='verified')
            AND review_state NOT IN ('stale','rejected') ORDER BY rowid",[field(q,"id")])?;
        for fact in facts {
            if crate::journal::equipment_field(field(&fact, "field")) {
                items.push(field(&fact, "value").to_owned());
            }
        }
        let prior = field(q, "summary");
        if [
            "缺", "需要", "受限", "等待", "不足", "require", "need", "lack",
        ]
        .iter()
        .any(|v| prior.to_lowercase().contains(v))
        {
            items.push(prior.to_owned());
        }
        items.retain(|s| !s.trim().is_empty());
        let terms = items.clone();
        items.retain(|s| !terms.iter().any(|other| other != s && other.contains(s)));
        items.dedup();
        q["condition"] = json!(items.join("  "));
    }
    list.retain(|q| !field(q, "condition").is_empty());
    Ok(list)
}

fn frequency(s: &str) -> Option<f64> {
    let value = s.to_ascii_lowercase();
    let mut measurements = ["带宽", "bandwidth"]
        .into_iter()
        .flat_map(|word| value.match_indices(word))
        .filter_map(|(i, unit)| measured(&value[i + unit.len()..]));
    let result = measurements.next()?;
    measurements.all(|v| v == result).then_some(result)
}

fn measured(rest: &str) -> Option<f64> {
    let rest = rest.split(['，', '、', ';', '；', ',', '|', '\n']).next()?;
    let first = rest.find(|c: char| c.is_ascii_digit())?;
    if first > 16
        || ["采样", "频率", "时钟", "未知"]
            .iter()
            .any(|w| rest[..first].contains(w))
    {
        return None;
    }
    let digits = &rest[first..];
    let end = digits.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    let number = digits[..end].parse::<f64>().ok()?;
    let unit = digits[end..].trim_start();
    let scale = if unit.starts_with("ghz") {
        1e9
    } else if unit.starts_with("mhz") {
        1e6
    } else if unit.starts_with("khz") {
        1e3
    } else if unit.starts_with("hz") {
        1.0
    } else {
        return None;
    };
    (number.is_finite() && number > 0.0).then_some(number * scale)
}

fn inventory(source: &str, header: &str) -> bool {
    [source, header].iter().any(|title| {
        let title = title.chars().take(128).collect::<String>().to_lowercase();
        [
            "设备清单",
            "仪器清单",
            "设备台账",
            "入库单",
            "equipment list",
            "inventory",
        ]
        .iter()
        .any(|name| title.contains(name))
    })
}

// 步骤、问题和采购意向都不能证明设备已到。
fn observed(line: &str, listed: bool) -> bool {
    let data = line.to_lowercase();
    if data.contains(['?', '？'])
        || [
            "核对",
            "是否",
            "计划",
            "拟购",
            "需要",
            "待购",
            "尚未",
            "没有",
            "申请",
            "需求",
            "待采购",
            "未入库",
            "not available",
            "unavailable",
            "need to",
            "check the",
        ]
        .iter()
        .any(|word| data.contains(word))
    {
        return false;
    }
    if let Some((before, _)) = data.split_once('台') {
        let digits = before
            .trim_end()
            .rsplit(|c: char| !c.is_ascii_digit())
            .next()
            .unwrap_or_default();
        if let Ok(n) = digits.parse::<usize>() {
            return n > 0;
        }
    }
    listed
        || [
            "已到",
            "到货",
            "入库",
            "已购",
            "在用",
            "配有",
            "现有",
            "新增",
            "一台",
            "两台",
            "available",
            "received",
        ]
        .iter()
        .any(|word| data.contains(word))
}

fn assess(condition: &str, required: &str, line: &str) -> Option<String> {
    let need = condition.to_lowercase();
    let data = line.to_lowercase();
    let common = [
        ("示波器", "oscilloscope"),
        ("频谱仪", "spectrum analyzer"),
        ("光谱仪", "spectrometer"),
        ("显微镜", "microscope"),
        ("信号发生器", "signal generator"),
        ("激光器", "laser"),
        ("万用表", "multimeter"),
        ("锁相放大器", "lock-in amplifier"),
        ("真空泵", "vacuum pump"),
        ("工作站", "workstation"),
        ("服务器", "server"),
        ("传感器", "sensor"),
        ("电源", "supply"),
    ];
    let named = common.iter().any(|(cn, en)| {
        (need.contains(cn) || need.contains(en)) && (data.contains(cn) || data.contains(en))
    });
    let explicit = required.trim().to_lowercase();
    if !(named || (explicit.chars().count() >= 2 && data.contains(&explicit))) {
        return None;
    }
    if [
        "缺少",
        "尚无",
        "未到",
        "未购",
        "计划购",
        "报废",
        "维修中",
        "待采购",
        "不含",
        "示例",
        "清单模板",
        "no longer",
    ]
    .iter()
    .any(|p| data.contains(p))
    {
        return None;
    }
    let result = if need.contains("带宽") || need.contains("bandwidth") {
        match (frequency(condition), frequency(line)) {
            (_, None) => "同类设备出现，带宽未知",
            (Some(requires), Some(value)) if value < requires => "同类设备出现，标称带宽低于记录值",
            _ => "标有带宽，需核对型号和适用条件",
        }
    } else {
        "同类设备出现，规格待核对"
    };
    Some(result.to_owned())
}

pub fn observe(db: &Connection, file: &str, path: &Path, body: &str) -> Result<()> {
    if body.is_empty()
        || !db
            .prepare("SELECT 1 FROM records WHERE status='paused' LIMIT 1")?
            .exists([])?
    {
        return Ok(());
    }
    let questions = requirements(db)?;
    if !questions.is_empty() {
        match_lines(db, &questions, file, path, body)?;
    }
    Ok(())
}

fn match_lines(
    db: &Connection,
    questions: &[Value],
    file: &str,
    path: &Path,
    body: &str,
) -> Result<()> {
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let listed = inventory(&file_name, body.lines().next().unwrap_or_default());
    let version = format!("{:x}", Sha256::digest(body.as_bytes()));
    for q in questions {
        let condition = field(q, "condition");
        for (i, line) in body.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.chars().count() > 400 {
                continue;
            }
            let Some(reason) = assess(condition, field(q, "required"), line) else {
                continue;
            };
            if !observed(line, listed) {
                continue;
            }
            let locator = format!("{file_name} 第 {} 行", i + 1);
            db.execute("INSERT INTO revisit_clues(id,question,condition,file_id,version,locator,excerpt,assessment)
                VALUES(?,?,?,?,?,?,?,?)
                ON CONFLICT(question,condition,file_id,version) DO UPDATE
                SET locator=excluded.locator,excerpt=excluded.excerpt,assessment=excluded.assessment
                WHERE revisit_clues.state='pending' AND revisit_clues.excerpt!=excluded.excerpt",params![Uuid::new_v4().to_string(),field(q,"id"),condition,file,version,locator,line,reason])?;
            break;
        }
    }
    Ok(())
}

pub fn refresh(db: &Connection, id: &str) -> Result<usize> {
    local(db)?;
    let q: Vec<_> = requirements(db)?
        .into_iter()
        .filter(|r| r["id"] == id)
        .collect();
    ensure!(!q.is_empty(), "需要已暂停的问题及所缺条件");
    let mut stmt=db.prepare("SELECT f.id,min(l.path),f.body FROM files f JOIN locations l ON f.id=l.file_id
        WHERE l.state='available' AND f.extraction_state='indexed' AND length(f.body)>0 GROUP BY f.id")?;
    let mut cursor = stmt.query([])?;
    let mut count = 0;
    while let Some(row) = cursor.next()? {
        let body: String = row.get(2)?;
        let name: String = row.get(1)?;
        let fid: String = row.get(0)?;
        match_lines(db, &q, &fid, Path::new(&name), &body)?;
        count += 1;
    }
    Ok(count)
}

pub fn clues(db: &Connection, question: Option<&str>) -> Result<Vec<Value>> {
    let mut records=rows(db,"SELECT c.id,c.question,c.condition,c.file_id,c.version,c.locator,c.excerpt,c.assessment,c.created,r.title,
      substr(f.body,1,128) AS header,
      (SELECT l.path FROM locations l WHERE l.file_id=c.file_id AND l.state='available' ORDER BY l.path LIMIT 1) AS path
      FROM revisit_clues c JOIN records r ON r.id=c.question
      JOIN files f ON f.id=c.file_id
      WHERE (?1 IS NULL OR c.question=?1) AND r.status='paused' AND f.extraction_state='indexed' AND length(f.body)>0
        AND (c.state='pending' OR (c.state='deferred' AND c.revisit_after<=unixepoch()))
        AND EXISTS(SELECT 1 FROM locations l WHERE l.file_id=c.file_id AND l.state='available')
        ORDER BY c.rowid DESC",[question])?;
    records.retain_mut(|row| {
        let header = row
            .as_object_mut()
            .unwrap()
            .remove("header")
            .unwrap_or_default();
        let listed = inventory(
            field(row, "locator"),
            header
                .as_str()
                .unwrap_or_default()
                .lines()
                .next()
                .unwrap_or_default(),
        );
        observed(field(row, "excerpt"), listed)
    });
    Ok(records)
}

pub(super) fn verified_clue(db: &Connection, question: &str, clue: &str) -> Result<Value> {
    let src = clues(db, Some(question))?
        .into_iter()
        .find(|x| x["id"] == clue)
        .context("来源已变化，请重新核对")?;
    ensure!(
        requirements(db)?
            .iter()
            .any(|q| q["id"] == question && q["condition"] == src["condition"]),
        "所缺条件已变更"
    );
    let body: String = db.query_row(
        "SELECT body FROM files WHERE id=?",
        [field(&src, "file_id")],
        |r| r.get(0),
    )?;
    ensure!(
        format!("{:x}", Sha256::digest(body.as_bytes())) == field(&src, "version"),
        "原文版本已变更"
    );
    files::verify_source(db, field(&src, "file_id"), field(&src, "path"))?;
    Ok(src)
}

pub fn respond(db: &Connection, question: &str, clue: &str, later: bool) -> Result<()> {
    local(db)?;
    let tx = db.unchecked_transaction()?;
    verified_clue(&tx, question, clue)?;
    tx.execute(
        "UPDATE revisit_clues SET state=?,revisit_after=unixepoch()+86400 WHERE id=?",
        [if later { "deferred" } else { "irrelevant" }, clue],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn units_and_evidence() {
        let need = "缺少示波器 带宽 0.5 GHz";
        assert_eq!(frequency(need), Some(5e8));
        assert_eq!(frequency("带宽 500 MHz"), Some(5e8));
        assert_eq!(frequency("带宽足够的设备，带宽 500 MHz"), Some(5e8));
        assert_eq!(frequency("带宽 200 MHz，带宽 500 MHz"), None);
        assert_eq!(
            assess(need, "", "采购清单 示波器已到").unwrap(),
            "同类设备出现，带宽未知"
        );
        assert!(assess(need, "", "设备 示波器 带宽 250 MHz")
            .unwrap()
            .contains("低于"));
        assert!(assess(need, "", "示波器 带宽 1 GHz")
            .unwrap()
            .contains("核对"));
        assert!(assess(need, "", "示波器 带宽未知  采样率 1GHz")
            .unwrap()
            .contains("未知"));
        assert!(assess(need, "", "未购示波器").is_none());
        assert!(assess(need, "", "光谱仪 带宽 4 GHz").is_none());
    }
}
