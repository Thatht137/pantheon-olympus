use super::*;

pub fn questions(db: &Connection, query: &str) -> Result<Vec<Value>> {
    let mut result=rows(db,"SELECT r.id,r.title,r.summary,r.kind,r.status,r.created_at,q.blocker,q.required,q.revisit_on,q.next_step,
        (SELECT a.body FROM attempts a WHERE a.question=r.id ORDER BY a.rowid DESC LIMIT 1) AS previous,
        (SELECT count(*) FROM attempts a WHERE a.question=r.id) AS tries,
        (SELECT body FROM attempt_drafts WHERE question=r.id) AS draft,
        (SELECT clue FROM attempt_drafts WHERE question=r.id) AS draft_clue,
        (SELECT group_concat(e.value,' / ') FROM evidence e WHERE e.record_id=r.id AND e.field IN
        ('equipment','missing_equipment','instrument','device','缺少设备','设备缺口','所需设备','仪器','设备') AND e.review_state NOT IN ('stale','rejected')) AS equipment
        FROM records r LEFT JOIN questions q ON q.record_id=r.id
        WHERE r.kind IN ('study','experiment','question','research','discovery','paper') AND r.status!='archived'
        ORDER BY CASE r.status WHEN 'active' THEN 0 WHEN 'paused' THEN 1 WHEN 'completed' THEN 3 ELSE 2 END,
          ifnull((SELECT max(rowid) FROM attempts a WHERE a.question=r.id),0) DESC,r.updated_at DESC,r.title,r.id",[])?;
    let pending = clues(db, None)?;
    for row in &mut result {
        row["clues"] = json!(pending
            .iter()
            .filter(|c| c["question"] == row["id"])
            .collect::<Vec<_>>());
    }
    if !query.is_empty() {
        let key = query.to_lowercase();
        result.retain(|r| r.to_string().to_lowercase().contains(&key));
    }
    Ok(result)
}

pub fn story(db: &Connection, id: &str) -> Result<Value> {
    let mut item = catalog::get_record(db, id)?;
    item["attempts"]=rows(db,"SELECT a.event_id AS id,a.body,a.condition,a.created,e.date_value,c.locator,c.excerpt,c.file_id,c.assessment,
        (SELECT path FROM locations l WHERE l.file_id=c.file_id AND l.state='available' ORDER BY path LIMIT 1) AS path
        FROM attempts a JOIN events e ON e.id=a.event_id LEFT JOIN revisit_clues c ON c.id=a.clue
        WHERE a.question=? ORDER BY a.rowid DESC",[id])?.into();
    item["clues"] = clues(db, Some(id))?.into();
    Ok(item)
}

fn qualified(db: &Connection, id: &str) -> Result<()> {
    ensure!(db.prepare("SELECT 1 FROM records WHERE id=? AND kind IN ('study','experiment','question','research','discovery','paper') AND status!='archived'")?.exists([id])?,"请选择研究问题");
    Ok(())
}

pub fn promote(db: &Connection, from: &str, question: &str) -> Result<String> {
    local(db)?;
    let tx = db.unchecked_transaction()?;
    let name = question.trim();
    ensure!(!name.is_empty(), "请写下研究问题");
    let mut body = String::new();
    if !from.is_empty() {
        let row = catalog::get_record(&tx, from)?;
        ensure!(row["kind"] == "idea" || row["kind"] == "note", "请选择速记");
        body = field(&row, "summary").into();
        if body.is_empty() {
            body = field(&row, "title").into();
        }
        ensure!(
            !tx.prepare("SELECT 1 FROM links WHERE from_id=? AND relation='提出' AND confirmed=1")?
                .exists([from])?,
            "速记已关联研究问题"
        );
    }
    let result = catalog::edit(
        &tx,
        "create",
        &json!({"kind":"study","title":name,"summary":body}),
    )?;
    let id = field(&result, "id");
    if !from.is_empty() {
        add_link(&tx, from, id, "提出", "原始速记")?;
    }
    catalog::edit(
        &tx,
        "event",
        &json!({"record_id":id,"kind":"question","date_value":today()}),
    )?;
    ws::activity(&tx, "QUESTION", id, name, "")?;
    tx.commit()?;
    Ok(id.to_owned())
}

pub fn configure(db: &Connection, id: &str, key: &str, text: &str) -> Result<()> {
    local(db)?;
    ensure!(
        matches!(key, "blocker" | "required" | "next_step" | "revisit_on"),
        "不支持此项"
    );
    qualified(db, id)?;
    if key == "revisit_on" && !text.is_empty() {
        chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").context("请用 YYYY-MM-DD")?;
    }
    let tx = db.unchecked_transaction()?;
    tx.execute("INSERT OR IGNORE INTO questions(record_id) VALUES(?)", [id])?;
    tx.execute(
        &format!("UPDATE questions SET {key}=? WHERE record_id=?"),
        [text, id],
    )?;
    tx.execute(
        "UPDATE records SET updated_at=CURRENT_TIMESTAMP WHERE id=?",
        [id],
    )?;
    if matches!(key, "blocker" | "required") {
        tx.execute("UPDATE revisit_clues SET state='irrelevant' WHERE question=? AND state IN ('pending','deferred')",[id])?;
    }
    tx.commit()?;
    Ok(())
}

pub fn change_status(db: &Connection, id: &str, from: &str, to: &str) -> Result<()> {
    local(db)?;
    ensure!(matches!(to, "paused" | "active" | "completed"), "状态无效");
    let tx = db.unchecked_transaction()?;
    qualified(&tx, id)?;
    ensure!(
        tx.prepare("SELECT 1 FROM records WHERE status=? AND id=?")?
            .exists([from, id])?,
        "状态已变化，请刷新"
    );
    let row = catalog::edit(
        &tx,
        "update",
        &json!({"id":id,"status":to,"date_value":today()}),
    )?;
    ws::activity(&tx, "STATUS", id, field(&row, "title"), to)?;
    tx.commit()?;
    Ok(())
}

pub fn draft(db: &Connection, id: &str, body: &str, clue: &str) -> Result<()> {
    local(db)?;
    qualified(db, id)?;
    if body.trim().is_empty() {
        db.execute("DELETE FROM attempt_drafts WHERE question=?", [id])?;
        return Ok(());
    }
    let clue = (!clue.is_empty()).then_some(clue);
    db.execute(
        "INSERT INTO attempt_drafts(question,body,clue) VALUES(?,?,?)
        ON CONFLICT(question) DO UPDATE SET body=excluded.body,clue=excluded.clue",
        params![id, body, clue],
    )?;
    Ok(())
}

pub fn attempt(db: &Connection, id: &str, body: &str, clue: &str) -> Result<()> {
    local(db)?;
    ensure!(!body.trim().is_empty(), "请写下本次尝试");
    let tx = db.unchecked_transaction()?;
    qualified(&tx, id)?;
    let current: (String, String, String) = tx.query_row(
        "SELECT title,coalesce(q.blocker,''),coalesce(q.required,'')
        FROM records r LEFT JOIN questions q ON r.id=q.record_id WHERE r.id=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let mut condition = [current.1, current.2]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ");
    if !clue.is_empty() {
        let source = verified_clue(&tx, id, clue)?;
        condition = field(&source, "condition").into();
        tx.execute("UPDATE revisit_clues SET state='used' WHERE id=?", [clue])?;
    }
    let event = catalog::edit(
        &tx,
        "event",
        &json!({"record_id":id,"kind":"attempt","date_value":today()}),
    )?;
    tx.execute(
        "INSERT INTO attempts(event_id,question,body,condition,clue) VALUES(?,?,?,?,?)",
        params![
            field(&event, "event_id"),
            id,
            body.trim(),
            condition,
            (!clue.is_empty()).then_some(clue)
        ],
    )?;
    tx.execute("DELETE FROM attempt_drafts WHERE question=?", [id])?;
    ws::activity(&tx, "ATTEMPT", id, &current.0, body.trim())?;
    ws::pin_context(&tx, id, &current.0, "research", body.trim(), "ATTEMPT")?;
    tx.commit()?;
    Ok(())
}
