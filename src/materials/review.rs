use super::*;

pub(super) fn proposals(db: &Connection, all: bool) -> Result<Vec<Value>> {
    rows(db,"SELECT g.id,1 AS 'case',g.title,g.kind,g.snippet,g.locator,g.locator AS reason,g.source,g.subject,
        g.fingerprint,g.rule,g.state,g.created,
        (SELECT proposed FROM material_fields WHERE group_id=g.id AND field='year') AS source_year,
        (SELECT group_concat(r.title,'  ') FROM material_files a JOIN records r ON a.file_id=r.id WHERE a.group_id=g.id) AS files,
        (SELECT count(*) FROM material_files a JOIN locations l ON l.file_id=a.file_id
          WHERE a.group_id=g.id AND l.state='available') AS originals,
        EXISTS(SELECT 1 FROM material_fields f JOIN evidence e ON e.record_id=g.subject AND e.field=f.field
          WHERE f.group_id=g.id AND e.value!=f.proposed) AS conflict
        FROM material_groups g WHERE (? OR g.state='open' OR (g.state='deferred' AND g.until_time<=unixepoch()))
        AND EXISTS(SELECT 1 FROM locations l WHERE l.file_id=g.source AND l.state='available')
        ORDER BY g.created DESC,g.rowid DESC",[all])
}

pub fn queue(db: &Connection, all: bool) -> Result<Vec<Value>> {
    let mut list = proposals(db, all)?;
    if !all {
        list.extend(catalog::drafts::groups(db, "")?);
        list.extend(rows(db,"SELECT 'copy:'||f.id AS id,f.id AS file_id,r.title,'file' AS kind,'同版副本' AS reason,
            count(*) AS originals FROM files f JOIN records r ON f.id=r.id JOIN locations l ON l.file_id=f.id
            WHERE l.state='available' GROUP BY f.id HAVING count(*)>1 ORDER BY r.title LIMIT 200",[])?);
        list.extend(rows(
            db,
            "SELECT 'path:'||l.rowid AS id,l.file_id,r.title,'file' AS kind,l.state,l.path,
            CASE WHEN l.state='changed' THEN '版本已变化' ELSE '位置不可用' END AS reason
            FROM locations l JOIN records r ON l.file_id=r.id WHERE l.state!='available'
            ORDER BY l.last_seen DESC LIMIT 200",
            [],
        )?);
        list.extend(rows(
            db,
            "SELECT 'grant:'||rowid AS id,kind,'MCP' AS title,'访问请求' AS reason,state
             FROM handoffs WHERE expires>unixepoch() ORDER BY expires",
            [],
        )?);
    }
    Ok(list)
}

fn current(db: &Connection, id: &str) -> Result<Value> {
    if id.is_empty() {
        return Ok(Value::Null);
    }
    let mut item = catalog::get_record(db, id)?;
    item["facts"]=json!(rows(db,"SELECT id,field,value,file_id,locator,origin,review_state FROM evidence WHERE record_id=? ORDER BY id",[id])?);
    item["linked"] = json!(rows(
        db,
        "SELECT file_id FROM record_files WHERE record_id=? ORDER BY file_id",
        [id]
    )?);
    item["modified"] = db
        .query_row("SELECT updated_at FROM records WHERE id=?", [id], |r| {
            r.get::<_, String>(0)
        })?
        .into();
    Ok(item)
}

pub fn check(db: &Connection, id: &str, existing: Option<&str>) -> Result<Value> {
    let mut group=rows(db,"SELECT g.id,g.kind,g.title,g.subject,g.snippet,g.locator,g.state,g.fingerprint,
        g.source,g.rule,g.until_time,f.body FROM material_groups g JOIN files f ON f.id=g.source WHERE g.id=?",[id])?
        .pop().context("公示已变更")?;
    ensure!(
        digest(field(&group, "body")) == field(&group, "fingerprint"),
        "正文已变化，请重新提取"
    );
    group.as_object_mut().unwrap().remove("body");
    let subject = existing
        .unwrap_or_else(|| field(&group, "subject"))
        .to_owned();
    let before = current(db, &subject)?;
    if let Some(s) = existing {
        ensure!(
            s.is_empty() || before["kind"] == group["kind"],
            "请关联同类档案"
        );
    }
    let mut fields = rows(
        db,
        "SELECT field,proposed,previous FROM material_fields WHERE group_id=? ORDER BY rowid",
        [id],
    )?;
    for fact in &mut fields {
        let name = field(fact, "field");
        let old = prior(db, &subject, name)?;
        let same = !old.is_empty() && fact["proposed"] == old;
        let wrong_year = if name == "year" && !subject.is_empty() {
            db.prepare("SELECT 1 FROM events WHERE record_id=? AND date_value IS NOT NULL AND substr(date_value,1,4)!=?")?
                .exists([&subject,field(fact,"proposed")])?
        } else {
            false
        };
        let verified = same
            && db
                .prepare("SELECT 1 FROM certified_facts WHERE record_id=? AND field=? AND value=?")?
                .exists([&subject, name, field(fact, "proposed")])?;
        fact["conflict"] = json!((!old.is_empty() && !same) || wrong_year);
        fact["same"] = json!(verified);
        fact["current"] = json!(old);
    }
    let files=rows(db,"SELECT a.file_id,l.path,l.root_id,f.content_hash,l.fingerprint,l.mtime_ns,
            f.extraction_state,f.size,CASE WHEN a.file_id=g.source THEN 1 ELSE 0 END AS notice
        FROM material_groups g JOIN material_files a ON a.group_id=g.id JOIN locations l ON a.file_id=l.file_id
        JOIN files f ON f.id=a.file_id WHERE g.id=? AND l.state='available' ORDER BY notice DESC,l.path",[id])?;
    ensure!(files.iter().any(|f| f["notice"] == 1), "公示位置不可用");
    group["initial_subject"] = group["subject"].clone();
    group["subject"] = json!(subject);
    group["before"] = before;
    group["fields"] = fields.into();
    group["files"] = files.into();
    Ok(group)
}

pub fn decision(db: &Connection, plan: &Value, state: &str, days: i64) -> Result<()> {
    require_local(db)?;
    ensure!(
        matches!(state, "deferred" | "ignored" | "open") && matches!(days, 0 | 1 | 7),
        "不支持的操作"
    );
    let tx = db.unchecked_transaction()?;
    let id = field(plan, "id");
    ensure!(
        check(&tx, id, Some(field(plan, "subject")))? == *plan,
        "原始材料已改变，请重新预览"
    );
    ensure!(tx.execute("UPDATE material_groups SET state=?1,until_time=CASE WHEN ?2>0 THEN unixepoch()+86400*?2 END
        WHERE id=?3 AND state!='applied'",params![state,days,id])?==1,"已核实，请先撤销");
    tx.commit()?;
    Ok(())
}

pub fn apply(
    db: &Connection,
    plan: &Value,
    indices: &[usize],
    attachments: bool,
) -> Result<String> {
    require_local(db)?;
    let group = field(plan, "id");
    let subject = field(plan, "subject");
    let facts = plan["fields"].as_array().context("没有字段")?;
    let selected = indices
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    ensure!(
        !selected.is_empty() && selected.len() == indices.len(),
        "请选择字段"
    );
    let tx = db.unchecked_transaction()?;
    ensure!(
        check(&tx, group, Some(subject))? == *plan,
        "材料或档案已改变，请重新预览"
    );
    ensure!(
        plan["state"] == "open"
            || (plan["state"] == "deferred"
                && plan["until_time"]
                    .as_i64()
                    .is_some_and(|n| n <= chrono::Utc::now().timestamp())),
        "此项已处理"
    );
    let mut files = Vec::new();
    for src in plan["files"].as_array().context("没有原件")? {
        if !attachments && src["notice"] != 1 {
            continue;
        }
        let fid = field(src, "file_id");
        files::verify_source(&tx, fid, field(src, "path"))?;
        if !files.contains(&fid) {
            files.push(fid);
        }
    }
    let mut id = subject.to_owned();
    if id.is_empty() {
        let record = catalog::edit(
            &tx,
            "create",
            &json!({"kind":plan["kind"],"title":plan["title"]}),
        )?;
        id = field(&record, "id").into();
    }
    let mut added = Vec::new();
    for f in files {
        if tx.execute(
            "INSERT OR IGNORE INTO record_files(record_id,file_id) VALUES(?,?)",
            [&id, f],
        )? == 1
        {
            added.push(f)
        }
    }
    let mut keys = vec![];
    let mut events = vec![];
    for index in selected {
        let fact = facts.get(index).context("字段位置已变更")?;
        ensure!(
            fact["conflict"] == false && fact["same"] == false,
            "该项存在冲突或已核实"
        );
        let result = catalog::edit(
            &tx,
            "evidence",
            &json!({"record_id":id,"field":fact["field"],"value":fact["proposed"],
            "file_id":plan["source"],"locator":plan["locator"],"origin":"review","review_state":"verified"}),
        )?;
        keys.push(result["evidence_id"].clone());
        if fact["field"] == "year"
            && !tx
                .prepare("SELECT 1 FROM events WHERE record_id=? AND date_value IS NOT NULL")?
                .exists([&id])?
        {
            let e = catalog::edit(
                &tx,
                "event",
                &json!({"record_id":id,"kind":plan["kind"],"date_value":fact["proposed"],"source_id":result["evidence_id"]}),
            )?;
            events.push(e["event_id"].clone());
        }
    }
    let op = Uuid::new_v4().to_string();
    let delta = json!({"evidence":keys,"events":events,"files":added,"created":subject.is_empty()});
    ensure!(tx.execute("UPDATE material_groups SET state='applied',subject=? WHERE id=? AND state IN ('open','deferred')",[&id,group])?==1,"已经处理");
    tx.execute(
        "INSERT INTO material_changes(id,group_id,subject,prior,applied,delta) VALUES(?,?,?,?,?,?)",
        params![
            op,
            group,
            id,
            plan["before"].to_string(),
            current(&tx, &id)?.to_string(),
            delta.to_string()
        ],
    )?;
    ws::activity(
        &tx,
        "VERIFY",
        &id,
        field(plan, "title"),
        field(plan, "locator"),
    )?;
    tx.commit()?;
    Ok(id)
}

pub fn reverse(db: &Connection, subject: Option<&str>) -> Result<Value> {
    let mut op=rows(db,"SELECT id,subject,group_id,prior,applied,delta FROM material_changes WHERE undone=0 AND (?1 IS NULL OR subject=?1)
        ORDER BY rowid DESC LIMIT 1",[subject])?.pop().context("没有可撤销的核实")?;
    for key in ["prior", "applied", "delta"] {
        op[key] = serde_json::from_str(field(&op, key))?;
    }
    let now = current(db, field(&op, "subject"))?;
    let mut differences = vec![];
    for (k, v) in op["applied"].as_object().context("无快照")? {
        if now[k] != *v {
            differences.push(json!({"field":k,"then":v,"now":now[k]}));
        }
    }
    op["changed"] = json!(differences);
    Ok(op)
}

pub fn undo(db: &Connection, plan: &Value) -> Result<()> {
    require_local(db)?;
    let tx = db.unchecked_transaction()?;
    let rid = field(plan, "subject");
    ensure!(
        reverse(&tx, Some(rid))? == *plan && plan["changed"] == json!([]),
        "核实后另有修改，未覆盖任何字段"
    );
    let delta = &plan["delta"];
    for (table, k) in [("events", "events"), ("evidence", "evidence")] {
        for v in delta[k].as_array().context("撤销数据不完整")? {
            ensure!(
                tx.execute(
                    &format!("DELETE FROM {table} WHERE record_id=? AND id=?"),
                    [rid, v.as_str().unwrap_or("")]
                )? == 1,
                "字段已改变"
            );
        }
    }
    for file in delta["files"].as_array().context("文件差异缺失")? {
        tx.execute(
            "DELETE FROM record_files WHERE record_id=? AND file_id=?",
            [rid, file.as_str().unwrap_or("")],
        )?;
    }
    if delta["created"] == true {
        ensure!(!tx.prepare("SELECT 1 FROM captures WHERE source_id=?1 UNION ALL SELECT 1 FROM inventory_refs WHERE record_id=?1")?.exists([rid])?,"档案已被引用");
        tx.execute("DELETE FROM records WHERE id=?", [rid])?;
    } else {
        tx.execute(
            "UPDATE records SET updated_at=? WHERE id=?",
            [field(&plan["prior"], "modified"), rid],
        )?;
    }
    tx.execute(
        "UPDATE material_changes SET undone=1 WHERE id=?",
        [field(plan, "id")],
    )?;
    tx.execute(
        "UPDATE material_groups SET state='undone' WHERE id=?",
        [field(plan, "group_id")],
    )?;
    ws::activity(&tx, "UNDO", rid, field(&plan["applied"], "title"), "")?;
    tx.commit()?;
    Ok(())
}
