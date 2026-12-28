use super::*;

pub fn previous(db: &Connection, current: &str) -> Result<Option<String>> {
    if preference(db, "history")?.as_deref() == Some("off") {
        return Ok(None);
    }
    Ok(db
        .query_row(
            "SELECT c.object_id FROM work_context c JOIN records r ON r.id=c.object_id
        WHERE device=?1 AND r.kind='project' AND r.status!='archived' AND r.id!=?2
        ORDER BY touched DESC LIMIT 1 OFFSET (?2='')",
            params![device(), current],
            |row| row.get(0),
        )
        .optional()?)
}

pub(super) fn order(db: &Connection, id: &str, docs: &mut Vec<Value>) -> Result<()> {
    let mut q=db.prepare("SELECT path,position FROM project_favorites WHERE device=? AND project=? ORDER BY position")?;
    let mut pinned = q
        .query_map(params![device(), id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    if pinned.is_empty() {
        return Ok(());
    }
    for doc in docs.iter_mut() {
        if let Some(n) = pinned.remove(doc["path"].as_str().unwrap_or_default()) {
            doc["favorite"] = json!(n);
        }
    }
    for (path, n) in pinned {
        let title = Path::new(&path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&path);
        docs.push(json!({"path":path,"title":title,"state":"missing","favorite":n}));
    }
    docs.sort_by_key(|d| d["favorite"].as_i64().unwrap_or(i64::MAX));
    Ok(())
}

pub fn favorite(db: &Connection, id: &str, path: &str, shift: i32) -> Result<()> {
    ensure!(!db::is_demo(db), "演示只读");
    let tx = db.unchecked_transaction()?;
    let machine = device();
    let list = docs(&tx, id, path)?;
    let index = list
        .iter()
        .position(|d| d["path"] == path)
        .context("文件已变化")?;
    let doc = &list[index];
    if shift != 0 {
        let other = list
            .get(index.saturating_add_signed(shift as isize))
            .filter(|d| d["favorite"].is_number());
        if let (Some(n), Some(other)) = (doc["favorite"].as_i64(), other) {
            tx.execute(
                "UPDATE project_favorites SET position=CASE WHEN path=?3 THEN ?5 ELSE ?6 END
                WHERE device=?1 AND project=?2 AND path IN (?3,?4)",
                params![
                    machine,
                    id,
                    path,
                    other["path"].as_str(),
                    other["favorite"].as_i64(),
                    n
                ],
            )?;
        }
    } else if doc["favorite"].is_number() {
        tx.execute(
            "DELETE FROM project_favorites WHERE device=? AND project=? AND path=?",
            params![machine, id, path],
        )?;
    } else {
        ensure!(doc["state"] != "missing", "文件已离线");
        tx.execute("INSERT INTO project_favorites(device,project,path,position,root_id,source_id)
            SELECT ?1,?2,?3,coalesce(max(position),0)+1,?4,?5 FROM project_favorites WHERE device=?1 AND project=?2",
            params![machine,id,path,doc["root_id"].as_str(),doc["source_id"].as_i64()])?;
    }
    tx.commit()?;
    Ok(())
}

pub fn reading(db: &Connection, doc: &Value) -> Result<(usize, usize)> {
    if !doc["file_id"].is_string() || preference(db, "history")?.as_deref() == Some("off") {
        return Ok((0, 0));
    }
    Ok(db.query_row("SELECT body,side FROM reading_positions WHERE device=? AND project=? AND path=? AND file_id=?",
        params![device(),doc["project"].as_str(),doc["path"].as_str(),doc["file_id"].as_str()],
        |r|Ok((r.get(0)?,r.get(1)?))).optional()?.unwrap_or_default())
}

pub fn save_reading(db: &Connection, doc: &Value, offsets: (usize, usize)) -> Result<()> {
    if db::is_demo(db)
        || !doc["project"].is_string()
        || !doc["file_id"].is_string()
        || preference(db, "history")?.as_deref() == Some("off")
    {
        return Ok(());
    }
    db.execute(
        "INSERT OR REPLACE INTO reading_positions(device,project,path,file_id,root_id,body,side)
        SELECT ?1,?2,path,file_id,root_id,?5,?6 FROM locations
        WHERE path=?3 AND file_id=?4 AND state='available'",
        params![
            device(),
            doc["project"].as_str(),
            doc["path"].as_str(),
            doc["file_id"].as_str(),
            offsets.0,
            offsets.1
        ],
    )?;
    Ok(())
}
