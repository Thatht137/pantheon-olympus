use super::*;

pub fn ideas(db: &Connection, query: &str, center: &str) -> Result<Vec<Value>> {
    rows(db,"SELECT r.id,r.title,r.kind,r.summary,r.status,
        (c.record_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM links l WHERE l.from_id=r.id AND l.confirmed=1)) AS loose,
        c.anchor,c.created
        FROM records r LEFT JOIN captures c ON r.id=c.record_id
        WHERE (r.id=?2 OR r.kind IN ('idea','note','question','study','experiment','discovery'))
        AND (?1='' OR instr(lower(r.title||' '||r.summary),lower(?1)) OR r.id=?2)
        ORDER BY c.created DESC,c.rowid DESC,r.updated_at DESC,r.rowid DESC",[query,center])
}
pub fn adjacent(db: &Connection, id: &str, include: bool, relation: &str) -> Result<Vec<Value>> {
    rows(db,"SELECT r.id,r.title,r.kind,r.summary,l.relation,l.confirmed,l.origin,
        l.from_id,l.to_id,CASE WHEN l.from_id=?1 THEN 'out' ELSE 'in' END AS direction,
        coalesce(n.basis,CASE WHEN confirmed=1 AND l.origin='manual' THEN '手动关联' ELSE l.origin END) AS basis
        FROM links l JOIN records r ON r.id=CASE WHEN l.from_id=?1 THEN l.to_id ELSE l.from_id END
        LEFT JOIN link_notes n USING(from_id,relation,to_id)
        WHERE (l.from_id=?1 OR l.to_id=?1) AND (l.confirmed=1 OR ?2)
        AND (?3='' OR l.relation=?3) ORDER BY l.confirmed DESC,l.rowid DESC,r.id",params![id,include,relation])
}
pub fn add_link(db: &Connection, from: &str, to: &str, verb: &str, basis: &str) -> Result<()> {
    local(db)?;
    let verb = verb.trim();
    ensure!(
        from != to && !verb.is_empty() && verb.chars().count() <= 48,
        "请选择其他节点并填入关系"
    );
    let tx = if db.is_autocommit() {
        Some(db.unchecked_transaction()?)
    } else {
        None
    };
    ensure!(
        db.execute(
            "INSERT OR IGNORE INTO links(from_id,relation,to_id,origin,confirmed)
       VALUES(?,?,?,'manual',1)",
            [from, verb, to]
        )? == 1,
        "关系已存在"
    );
    let basis = if basis.trim().is_empty() {
        "手动关联"
    } else {
        basis.trim()
    };
    db.execute(
        "INSERT INTO link_notes VALUES(?,?,?,?)",
        [from, verb, to, basis],
    )?;
    let title: String =
        db.query_row("SELECT title FROM records WHERE id=?", [from], |r| r.get(0))?;
    ws::activity(db, "LINK", from, &title, verb)?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(())
}
pub fn remove_link(db: &Connection, id: &str, edge: &Value) -> Result<()> {
    local(db)?;
    let tx = db.unchecked_transaction()?;
    ensure!(
        adjacent(&tx, id, true, "")?.contains(edge),
        "关系已变更，请重新核对"
    );
    ensure!(
        tx.execute(
            "DELETE FROM links WHERE from_id=? AND relation=? AND to_id=?",
            [
                field(edge, "from_id"),
                field(edge, "relation"),
                field(edge, "to_id")
            ]
        )? == 1,
        "未找到关联"
    );
    ws::activity(
        &tx,
        "UNLINK",
        id,
        field(edge, "title"),
        field(edge, "relation"),
    )?;
    tx.commit()?;
    Ok(())
}
