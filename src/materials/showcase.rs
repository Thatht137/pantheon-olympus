use super::*;
use std::{fs::OpenOptions, io::Write};

pub fn exhibits(db: &Connection, query: &str) -> Result<Vec<Value>> {
    let mut items=rows(db,"SELECT r.id,r.kind,r.title,r.status,r.summary,s.featured,s.collected,
            EXISTS(SELECT 1 FROM certified_works w WHERE w.id=r.id) AS official,
            EXISTS(SELECT 1 FROM evidence e JOIN evidence c ON c.record_id=e.record_id
                AND c.field=e.field AND c.value!=e.value WHERE e.record_id=r.id) AS conflict,
            (SELECT e.date_value FROM events e WHERE e.record_id=r.id AND date_value IS NOT NULL
                ORDER BY e.date_value DESC LIMIT 1) AS date_value,
            (SELECT f.value FROM certified_facts f WHERE f.record_id=r.id AND f.field='role' LIMIT 1) AS role,
            (SELECT f.value FROM certified_facts f WHERE f.record_id=r.id AND f.field='contribution' LIMIT 1) AS contribution,
            (SELECT f.value FROM certified_facts f WHERE f.record_id=r.id AND f.field='stage' LIMIT 1) AS stage,
            (SELECT count(*) FROM record_files a JOIN locations l ON a.file_id=l.file_id
                WHERE a.record_id=r.id AND l.state='available') AS originals,
            (SELECT group_concat(alias,' ') FROM aliases a WHERE r.id=a.record_id) AS aliases,
            (SELECT group_concat(tag,' ') FROM tags t WHERE r.id=t.record_id) AS tags
         FROM records r LEFT JOIN showcase s ON s.record_id=r.id
         WHERE r.kind IN ('award','paper','exhibit','achievement','experience','patent','publication','work','prototype','competition','certificate')
            AND r.status!='archived'
         ORDER BY coalesce(s.featured,0) DESC,date_value DESC,r.title COLLATE NOCASE,r.id",[])?;
    for item in &mut items {
        if item["conflict"] == 1
            && db
                .prepare(
                    "SELECT 1 FROM evidence e JOIN evidence c ON e.record_id=c.record_id
           AND e.field=c.field AND e.value!=c.value WHERE e.record_id=? AND e.field='year'",
                )?
                .exists([field(item, "id")])?
        {
            item["date_value"] = Value::Null;
        }
    }
    if !query.is_empty() {
        items.retain(|r| {
            let text = r.to_string().to_lowercase();
            query
                .split_whitespace()
                .all(|w| text.contains(&w.to_lowercase()))
        });
    }
    Ok(items)
}

pub fn feature(db: &Connection, id: &str) -> Result<()> {
    require_local(db)?;
    let tx = db.unchecked_transaction()?;
    let clear = tx
        .prepare("SELECT 1 FROM showcase WHERE record_id=? AND featured=1")?
        .exists([id])?;
    tx.execute("UPDATE showcase SET featured=0 WHERE featured=1", [])?;
    if !clear {
        tx.execute("INSERT INTO showcase(record_id,featured) VALUES(?,1) ON CONFLICT(record_id) DO UPDATE SET featured=1",[id])?;
    }
    tx.commit()?;
    Ok(())
}

pub fn collect(db: &Connection, id: &str) -> Result<()> {
    require_local(db)?;
    ensure!(db.prepare("SELECT 1 FROM certified_works WHERE id=?1 UNION ALL SELECT 1 FROM showcase WHERE record_id=?1 AND collected=1")?
        .exists([id])?,"还没有可导出的核实字段");
    db.execute("INSERT INTO showcase(record_id,collected) VALUES(?,1) ON CONFLICT(record_id) DO UPDATE SET collected=1-collected",[id])?;
    Ok(())
}

fn clean(v: &str) -> bool {
    let mut digits = 0;
    !v.trim().is_empty()
        && v.chars().count() <= 240
        && !v.chars().any(|c| {
            if c.is_ascii_digit() {
                digits += 1
            } else if !matches!(c, ' ' | '-' | '(' | ')' | '+') {
                digits = 0
            }
            c.is_control()
                || matches!(c, '@' | '\\' | '/' | '<' | '>' | '[' | ']' | '\u{60}')
                || digits >= 7
        })
        && ![
            "联系",
            "电话",
            "邮箱",
            "微信",
            "住址",
            "QQ",
            "地址",
            "身份证",
        ]
        .iter()
        .any(|term| v.contains(term))
}

pub fn summary(db: &Connection, id: &str) -> Result<String> {
    ensure!(
        db.prepare("SELECT 1 FROM certified_works WHERE id=?")?
            .exists([id])?,
        "材料不足或记录有冲突"
    );
    let facts=rows(db,"SELECT DISTINCT field,value FROM certified_facts WHERE record_id=?
        AND field IN ('title','year','level','grade','prize','role','contribution','stage','result','publication','achievement')
        ORDER BY CASE field WHEN 'title' THEN 0 WHEN 'year' THEN 1 WHEN 'level' THEN 2 WHEN 'grade' THEN 3 WHEN 'role' THEN 4 ELSE 5 END,field",[id])?;
    let mut values = Vec::new();
    for fact in facts {
        let value = field(&fact, "value");
        if clean(value) {
            values.push(format!("{}  {}", label(field(&fact, "field")), value));
        }
    }
    ensure!(!values.is_empty(), "没有可公开的核实字段");
    Ok(values.join("\n"))
}

pub fn export_text(db: &Connection) -> Result<String> {
    let mut lines = vec!["# 材料清单".to_owned()];
    let items = rows(
        db,
        "SELECT s.record_id FROM showcase s WHERE s.collected=1 ORDER BY s.featured DESC,s.rowid",
        [],
    )?;
    ensure!(!items.is_empty(), "清单为空");
    for (i, r) in items.iter().enumerate() {
        let content = summary(db, field(r, "record_id"))?;
        lines.push(format!("\n## {:02}\n", i + 1));
        lines.extend(content.lines().map(|s| format!("- {s}")));
    }
    Ok(lines.join("\n") + "\n")
}

pub fn write_export(db: &Connection, preview: &str, path: &Path) -> Result<()> {
    require_local(db)?;
    ensure!(
        path.is_absolute()
            && path
                .extension()
                .is_some_and(|ext| ext == "md" || ext == "txt"),
        "请选择 .md 或 .txt 绝对路径"
    );
    ensure!(
        !path
            .components()
            .any(|p| matches!(p, std::path::Component::ParentDir)),
        "目录不能包含上级跳转"
    );
    #[cfg(windows)]
    ensure!(
        !path.to_string_lossy().starts_with("\\\\") && !path.to_string_lossy()[2..].contains(':'),
        "请选择本机文件"
    );
    db::safe_path(path)?;
    let tx = db.unchecked_transaction()?;
    ensure!(export_text(&tx)? == preview, "清单已变更，请重新预览");
    let mut open = OpenOptions::new();
    open.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    let mut file = open.open(path).context("没有写入，请选择不存在的新文件")?;
    file.write_all(preview.as_bytes())?;
    file.sync_all()?;
    Ok(())
}
