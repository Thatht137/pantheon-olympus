use crate::{
    catalog::{self, rows},
    db, files,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub mod excerpt;
mod search;
pub mod workset;
pub use search::{condition, find, unindexed, without_filter};

pub fn device() -> String {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_default();
    format!(
        "{:x}",
        Sha256::digest(format!("{}:{host}", std::env::consts::OS))
    )
}

pub fn preference(db: &Connection, key: &str) -> Result<Option<String>> {
    Ok(db
        .query_row("SELECT value FROM settings WHERE key=?", [key], |r| {
            r.get(0)
        })
        .optional()?)
}

pub fn set(db: &Connection, key: &str, val: &str) -> Result<()> {
    ensure!(!db::is_demo(db), "演示只读");
    db.execute("INSERT OR REPLACE INTO settings VALUES(?,?)", [key, val])?;
    Ok(())
}

pub fn activity(
    db: &Connection,
    source: &str,
    object: &str,
    label: &str,
    target: &str,
) -> Result<()> {
    if db::is_demo(db) || preference(db, "history")?.as_deref() == Some("off") {
        return Ok(());
    }
    db.execute(
        "INSERT INTO activities(source,object_id,label,target) VALUES(?,?,?,?)",
        [source, object, label, target],
    )?;
    Ok(())
}

pub fn remember(db: &Connection, id: &str, route: &str, anchor: &str, action: &str) -> Result<()> {
    if db::is_demo(db)
        || id.is_empty()
        || id.starts_with("draft:")
        || preference(db, "history")?.as_deref() == Some("off")
    {
        return Ok(());
    }
    let Some(title) = db
        .query_row("SELECT title FROM records WHERE id=?", [id], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
    else {
        return Ok(());
    };
    let tx = db.unchecked_transaction()?;
    pin_context(&tx, id, &title, route, anchor, action)?;
    if action != "resume" {
        activity(&tx, action, id, &title, anchor)?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn pin_context(
    db: &Connection,
    id: &str,
    title: &str,
    route: &str,
    anchor: &str,
    action: &str,
) -> Result<()> {
    if db::is_demo(db) || preference(db, "history")?.as_deref() == Some("off") {
        return Ok(());
    }
    let machine = device();
    db.execute("INSERT INTO work_context(device,object_id,title,route,anchor,last_action,touched)
        VALUES(?1,?2,?3,?4,?5,?6,max(cast(unixepoch('subsec')*1000 AS INTEGER),ifnull((SELECT max(touched)+1 FROM work_context WHERE device=?1),0)))
        ON CONFLICT(device,object_id) DO UPDATE SET title=excluded.title,route=excluded.route,
        anchor=CASE WHEN excluded.anchor='' THEN work_context.anchor ELSE excluded.anchor END,
        last_action=excluded.last_action,touched=excluded.touched",
        params![machine,id,title,route,anchor,action])?;
    Ok(())
}

pub fn last(db: &Connection) -> Result<Option<String>> {
    let override_id = preference(db, "start_object")?.filter(|id| !id.is_empty());
    if override_id.is_some() {
        return Ok(override_id);
    }
    Ok(db
        .query_row(
            "SELECT object_id FROM work_context WHERE device=? ORDER BY touched DESC LIMIT 1",
            [device()],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn skip_stop(db: &Connection, id: &str, path: &str) -> Result<()> {
    ensure!(!db::is_demo(db), "演示只读");
    let tx = db.unchecked_transaction()?;
    let machine = device();
    if tx
        .prepare("SELECT 1 FROM records WHERE id=?")?
        .exists([id])?
    {
        ensure!(
            tx.execute(
                "UPDATE work_context SET anchor='' WHERE device=? AND object_id=? AND anchor=?",
                params![machine, id, path]
            )? == 1,
            "停点已变化"
        );
    } else {
        tx.execute(
            "DELETE FROM work_context WHERE device=? AND object_id=?",
            params![machine, id],
        )?;
        tx.execute(
            "DELETE FROM settings WHERE key='start_object' AND value=?",
            [id],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn projects(db: &Connection, all: bool) -> Result<Vec<Value>> {
    let mut items=rows(db,"SELECT r.id,r.title,r.kind,r.status,r.summary,r.number,r.version,
         COALESCE((SELECT path FROM project_devices d WHERE d.project=r.id AND d.device=?1),
           (SELECT p.path FROM project_paths p WHERE p.record_id=r.id ORDER BY p.rowid LIMIT 1),
           (SELECT path FROM roots WHERE record_id=r.id ORDER BY path LIMIT 1),'') AS path,
         coalesce(s.pinned,0) AS pinned,s.goal,s.next_step,s.git_enabled,c.anchor,c.last_action,
         cast(c.touched/1000 AS INTEGER) AS touched,
         CAST(strftime('%s',r.updated_at) AS INTEGER) AS updated
         FROM records r LEFT JOIN project_state s ON s.record_id=r.id
         LEFT JOIN work_context c ON c.object_id=r.id AND c.device=?1
         WHERE r.kind='project' AND (?2 OR r.status!='archived')
         ORDER BY pinned DESC,CASE r.status WHEN 'active' THEN 0 WHEN 'incubating' THEN 1 WHEN 'planned' THEN 2 WHEN 'paused' THEN 3 ELSE 4 END,
            c.touched DESC, r.number IS NULL,r.number,r.updated_at DESC,r.title COLLATE NOCASE,r.id",
            params![device(),all])?;
    if !all {
        if let Some(id) = last(db)?.filter(|id| !items.iter().any(|p| p["id"] == *id)) {
            let mut one=rows(db,"SELECT coalesce(r.id,c.object_id) AS id,coalesce(r.title,c.title) AS title,
                r.summary,coalesce(r.kind,'missing') AS kind,r.status,r.number,c.anchor,c.route,c.last_action,
                cast(c.touched/1000 AS INTEGER) AS touched FROM (SELECT ?1 AS id) q LEFT JOIN records r ON r.id=q.id
                LEFT JOIN work_context c ON c.object_id=q.id AND c.device=?2 WHERE r.id IS NOT NULL OR c.object_id IS NOT NULL",
                params![id,device()])?;
            if let Some(row) = one.pop() {
                items.insert(0, row);
            }
        }
    }
    Ok(items)
}

// 同名文件只补相异的目录，跳转仍用完整路径。
fn distinguish_files(rows: &mut [Value], key: &str) {
    let mut groups = std::collections::HashMap::<_, Vec<_>>::new();
    for row in rows {
        let Some(path) = row[key].as_str().map(Path::new).filter(|p| p.is_absolute()) else {
            continue;
        };
        if let Some(name) = path.file_name() {
            let owner = if row["kind"] == "file" {
                String::new()
            } else {
                row["id"].as_str().unwrap_or_default().to_owned()
            };
            groups
                .entry((owner, name.to_owned()))
                .or_default()
                .push(row);
        }
    }
    for group in groups.into_values().filter(|g| g.len() > 1) {
        let file = Path::new(group[0][key].as_str().unwrap());
        let base = file
            .ancestors()
            .skip(1)
            .find(|dir| {
                group
                    .iter()
                    .all(|r| Path::new(r[key].as_str().unwrap()).starts_with(dir))
            })
            .map(Path::to_owned);
        for row in group {
            let path = Path::new(row[key].as_str().unwrap());
            let short = base
                .as_ref()
                .and_then(|dir| path.strip_prefix(dir).ok())
                .unwrap_or(path);
            row["short_path"] = json!(short);
        }
    }
}

pub fn events(db: &Connection) -> Result<Vec<Value>> {
    let mut out=rows(db,"SELECT a.seq,a.object_id AS id,a.label AS title,a.source,a.happened AS touched,a.target AS anchor,r.kind
        FROM activities a LEFT JOIN records r ON r.id=a.object_id WHERE a.undone=0 ORDER BY a.seq DESC LIMIT 64",[])?;
    out.dedup_by(|older, newer| {
        older["source"] == "OPEN"
            && newer["source"] == "OPEN"
            && older["id"] == newer["id"]
            && older["anchor"] != ""
            && older["anchor"] == newer["anchor"]
    });
    distinguish_files(&mut out, "anchor");
    if out.is_empty() {
        out=rows(db,"SELECT r.id,r.title,e.kind AS source,e.date_value AS date FROM events e
            JOIN records r ON e.record_id=r.id WHERE e.date_value IS NOT NULL AND r.status!='archived'
            ORDER BY e.date_value DESC,e.rowid DESC LIMIT 24",[])?;
    }
    if out.is_empty() {
        out = rows(
            db,
            "SELECT id,title,'ADD' AS source,cast(strftime('%s',created_at) AS INTEGER) AS touched
            FROM records WHERE status!='archived' AND kind NOT IN ('file','plan')
            ORDER BY created_at DESC,rowid DESC LIMIT 6",
            [],
        )?;
    }
    let mut alerts=crate::memory::clues(db,None)?.into_iter().take(4).map(|v|{
        json!({"id":v["question"],"title":v["title"],"source":"REVISIT","anchor":v["assessment"],"touched":v["created"],"research":1,"clue":v["id"]})
    }).collect::<Vec<_>>();
    alerts.extend(rows(db,"SELECT q.record_id AS id,r.title,'REVIEW' AS source,q.revisit_on AS date,1 AS research,
        q.blocker AS anchor FROM questions q JOIN records r ON q.record_id=r.id
        WHERE q.revisit_on!='' AND q.revisit_on<=date('now','localtime') AND r.status='paused' ORDER BY q.revisit_on LIMIT 3",[])?);
    if !alerts.is_empty() {
        alerts.append(&mut out);
        return Ok(alerts);
    }
    Ok(out)
}

const ACTIVE: &str = "kind NOT IN ('file','plan') AND status!='archived'";
const STUDIES: &str = "kind IN ('experiment','study','discovery')";
const ORIGINALS:&str="FROM locations l JOIN roots r ON l.root_id=r.id
          WHERE l.state!='changed' AND NOT EXISTS(SELECT 1 FROM inventory_sources s WHERE s.path=r.path AND s.revision>0)";

pub fn stats(db: &Connection) -> Result<[usize; 5]> {
    Ok(db.query_row(
        &format!(
            "SELECT count(*),coalesce(sum({STUDIES}),0),
        (SELECT coalesce(sum(files),0) FROM inventory_sources)+(SELECT count(*) {ORIGINALS}),
        (SELECT count(*) FROM certified_works),
        coalesce(sum(status='paused'),0) FROM records WHERE {ACTIVE}"
        ),
        [],
        |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]),
    )?)
}

pub const STAT_PAGE: usize = 200;

pub fn stat_rows(db: &Connection, kind: usize, offset: usize) -> Result<Vec<Value>> {
    if kind == 2 {
        let count: usize =
            db.query_row(&format!("SELECT count(*) {ORIGINALS}"), [], |r| r.get(0))?;
        let mut entries = if offset < count {
            rows(
                db,
                &format!(
                    "SELECT l.file_id AS id,l.file_id,l.path,l.state,'file' AS kind {ORIGINALS}
                ORDER BY l.rowid LIMIT ? OFFSET ?"
                ),
                [STAT_PAGE, offset],
            )?
        } else {
            vec![]
        };
        for item in &mut entries {
            item["title"] = json!(Path::new(item["path"].as_str().unwrap_or_default())
                .file_name()
                .and_then(|s| s.to_str()));
        }
        if entries.len() < STAT_PAGE && !db::is_demo(db) {
            let mut page = files::inventory::list(
                db,
                "",
                offset.saturating_sub(count),
                STAT_PAGE - entries.len(),
            )?;
            for item in page["rows"].as_array_mut().into_iter().flatten() {
                item["item_id"] = item["id"].clone();
                item["id"] = json!(format!("item:{}", item["id"]));
                item["kind"] = json!("file");
                entries.push(item.take());
            }
        }
        distinguish_files(&mut entries, "path");
        return Ok(entries);
    }
    let filter = match kind {
        0 => "1",
        1 => STUDIES,
        3 => "id IN (SELECT id FROM certified_works)",
        4 => "status='paused'",
        _ => anyhow::bail!("无此分组"),
    };
    rows(
        db,
        &format!(
            "SELECT id,kind,title,status,summary FROM records WHERE {ACTIVE} AND {filter}
        ORDER BY updated_at DESC,title COLLATE NOCASE,id LIMIT ? OFFSET ?"
        ),
        [STAT_PAGE, offset],
    )
}

pub fn docs(db: &Connection, id: &str, anchor: &str) -> Result<Vec<Value>> {
    find_docs(db, id, anchor, "")
}

pub fn find_docs(db: &Connection, id: &str, anchor: &str, term: &str) -> Result<Vec<Value>> {
    let mut docs=rows(db,"WITH available AS (
        SELECT l.path,l.file_id,l.state,l.root_id FROM roots r JOIN locations l ON r.id=l.root_id WHERE r.record_id=?1
        UNION SELECT l.path,l.file_id,l.state,l.root_id FROM record_files q JOIN locations l ON q.file_id=l.file_id WHERE q.record_id=?1
    ), current AS (
        SELECT * FROM available WHERE state!='changed' AND (?4='' OR instr(lower(path),lower(?4))) ORDER BY path=?2 DESC,
        path IN (SELECT path FROM project_favorites WHERE project=?1 AND device=?3) DESC,path LIMIT 2000+(SELECT count(*) FROM project_favorites WHERE project=?1 AND device=?3)
    ) SELECT * FROM current ORDER BY path",params![id,anchor,device(),term])?;
    for row in &mut docs {
        row["title"] = json!(Path::new(row["path"].as_str().unwrap_or(""))
            .file_name()
            .and_then(|n| n.to_str()));
    }
    // 允许从已清点的上级目录取回本项目文件，独立子项目除外。
    let mut originals = rows(
        db,
        "WITH roots_for_project AS (
        SELECT path FROM project_paths WHERE record_id=?1
    ), nearby AS (
        SELECT i.id AS item_id,i.title,d.path AS folder,i.modified_ns,d.source_id
        FROM roots_for_project p JOIN inventory_directories d
            ON d.path>=p.path AND d.path<p.path||char(1114111)
            AND (d.path=p.path OR substr(d.path,1,length(p.path)+1)=p.path||?2)
        JOIN inventory_items i ON i.directory_id=d.id
        WHERE (?5='' OR instr(lower(d.path||?2||i.title),lower(?5)))
        AND NOT EXISTS (SELECT 1 FROM project_paths q WHERE q.record_id!=?1
            AND substr(q.path,1,length(p.path)+1)=p.path||?2
            AND (d.path=q.path OR substr(d.path,1,length(q.path)+1)=q.path||?2))
        ORDER BY (d.path||?2||i.title)=?3 DESC,
        (d.path||?2||i.title) IN (SELECT path FROM project_favorites WHERE project=?1 AND device=?4) DESC,
        i.modified_ns DESC,i.id DESC LIMIT 150+(SELECT count(*) FROM project_favorites WHERE project=?1 AND device=?4)
    ) SELECT * FROM nearby ORDER BY modified_ns DESC,item_id DESC",
        params![id, std::path::MAIN_SEPARATOR_STR, anchor, device(),term],
    )?;
    for row in &mut originals {
        row["path"] = json!(PathBuf::from(row["folder"].as_str().unwrap_or(""))
            .join(row["title"].as_str().unwrap_or("")));
    }
    let mut unique = std::collections::HashSet::new();
    docs.extend(originals);
    docs.retain(|r| unique.insert(r["path"].to_string()));
    if term.is_empty() {
        workset::order(db, id, &mut docs)?;
    }
    distinguish_files(&mut docs, "path");
    Ok(docs)
}

pub fn project_folder(db: &Connection, id: &str) -> Result<PathBuf> {
    ensure!(!db::is_demo(db), "演示只读");
    let path: String = db
        .query_row(
            "SELECT path FROM (SELECT path,0 AS rank,0 AS seq FROM project_devices WHERE project=?1 AND device=?2
               UNION ALL SELECT path,1,rowid FROM project_paths WHERE record_id=?1
               UNION ALL SELECT path,2,rowid FROM roots WHERE record_id=?1) ORDER BY rank,seq LIMIT 1",
            params![id,device()],
            |r| r.get(0),
        )
        .optional()?
        .context("没有项目目录")?;
    files::inventory::project_folder(db, Path::new(&path))
}

pub fn configure(db: &Connection, id: &str, field: &str, value: &str) -> Result<()> {
    project_setting(db, id, field, value, None)
}

pub fn project_setting(
    db: &Connection,
    id: &str,
    field: &str,
    value: &str,
    anchor: Option<&str>,
) -> Result<()> {
    ensure!(!db::is_demo(db), "演示只读");
    ensure!(
        matches!(field, "goal" | "next_step" | "pinned" | "git_enabled"),
        "设置无效"
    );
    let tx = db.unchecked_transaction()?;
    ensure!(
        tx.prepare("SELECT 1 FROM records WHERE id=? AND kind='project'")?
            .exists([id])?,
        "项目不可用"
    );
    tx.execute(
        "INSERT OR IGNORE INTO project_state(record_id) VALUES(?)",
        [id],
    )?;
    tx.execute(
        &format!("UPDATE project_state SET {field}=? WHERE record_id=?"),
        [value, id],
    )?;
    if let Some(path) = anchor {
        let title: String =
            tx.query_row("SELECT title FROM records WHERE id=?", [id], |r| r.get(0))?;
        let action = if field == "goal" { "GOAL" } else { "NEXT" };
        pin_context(&tx, id, &title, "project", path, action)?;
        activity(&tx, action, id, &title, value)?;
    }
    tx.commit()?;
    Ok(())
}

pub fn capture(db: &Connection, text: &str, source: &str, anchor: &str) -> Result<String> {
    ensure!(!db::is_demo(db) && !text.trim().is_empty(), "请输入正文");
    let tx = db.unchecked_transaction()?;
    let title = text.trim().chars().take(48).collect::<String>();
    let row = catalog::edit(
        &tx,
        "create",
        &json!({"kind":"idea","title":title,"summary":text.trim()}),
    )?;
    let id = row["id"].as_str().context("未保存")?;
    tx.execute(
        "INSERT INTO captures(record_id,source_id,anchor) VALUES(?1,
        (SELECT id FROM records WHERE id=?2),?3)",
        [id, source, anchor],
    )?;
    activity(&tx, "NOTE", id, &title, anchor)?;
    tx.commit()?;
    Ok(id.to_owned())
}

pub fn capture_source(db: &Connection, note: &str) -> Result<Option<Value>> {
    Ok(rows(
        db,
        "SELECT r.id,r.kind,r.title,c.anchor FROM captures c LEFT JOIN records r ON c.source_id=r.id
         WHERE c.record_id=? AND (r.id IS NOT NULL OR c.anchor!='')",
        [note],
    )?
    .pop())
}

pub fn undo_note(db: &Connection, id: &str) -> Result<()> {
    ensure!(!db::is_demo(db), "演示只读");
    let tx = db.unchecked_transaction()?;
    ensure!(
        tx.execute(
            "DELETE FROM records WHERE id=?1 AND kind='idea' AND updated_at=created_at
        AND id IN (SELECT record_id FROM captures)
        AND NOT EXISTS(SELECT 1 FROM links WHERE from_id=?1 OR to_id=?1)
        AND NOT EXISTS(SELECT 1 FROM evidence WHERE record_id=?1)
        AND NOT EXISTS(SELECT 1 FROM record_files WHERE record_id=?1)
        AND NOT EXISTS(SELECT 1 FROM tags WHERE record_id=?1)
        AND NOT EXISTS(SELECT 1 FROM aliases WHERE record_id=?1)
        AND NOT EXISTS(SELECT 1 FROM inventory_refs WHERE record_id=?1)",
            [id]
        )? == 1,
        "速记已经修改，请先核对"
    );
    tx.execute("UPDATE activities SET undone=1 WHERE object_id=?", [id])?;
    tx.execute("DELETE FROM work_context WHERE object_id=?", [id])?;
    tx.commit()?;
    Ok(())
}
