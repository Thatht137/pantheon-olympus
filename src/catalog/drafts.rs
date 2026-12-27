use super::{edit, rows};
use crate::files::inventory;
use anyhow::{ensure, Context, Result};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Value};

pub fn groups(db: &Connection, q: &str) -> Result<Vec<Value>> {
    let mut sql=String::from("SELECT s.id,s.kind,s.title,'pending' AS status,'local' AS privacy,
         count(*) AS originals,1 AS suggestion FROM suggestions s JOIN suggestion_items a ON a.suggestion=s.id
         WHERE 1");
    let mut args = Vec::new();
    for word in q.split_whitespace() {
        let (key, value) = word.split_once(':').unwrap_or(("", word));
        let param = args.len() + 1;
        match key {
            "type" => sql.push_str(&format!(" AND s.kind=?{param} COLLATE NOCASE")),
            "status" if value.eq_ignore_ascii_case("pending") => continue,
            "year" | "tag" | "status" => return Ok(Vec::new()),
            _ => {
                sql.push_str(&format!(" AND (instr(lower(s.title),?{param}) OR EXISTS(
                    SELECT 1 FROM suggestion_items b JOIN inventory_items i ON b.item_id=i.id
                    WHERE b.suggestion=s.id AND (instr(lower(i.title),?{param}) OR instr(lower(b.subject),?{param}))))"));
                args.push(word.to_ascii_lowercase());
                continue;
            }
        }
        args.push(value.to_owned());
    }
    sql.push_str(" GROUP BY s.id ORDER BY originals DESC,s.title,s.id");
    rows(db, &sql, params_from_iter(args))
}

pub fn detail(db: &Connection, row: &Value) -> Result<Value> {
    let mut item = row.clone();
    item["samples"] = Value::Array(rows(
        db,
        "SELECT i.title FROM suggestion_items a JOIN inventory_items i
        ON i.id=a.item_id WHERE a.suggestion=? ORDER BY i.title COLLATE NOCASE,i.id LIMIT 4",
        [row["id"].as_str().context("缺少分组")?],
    )?);
    Ok(item)
}

pub fn review(db: &Connection, id: &str) -> Result<Value> {
    let mut group = rows(db, "SELECT id,title,kind FROM suggestions WHERE id=?", [id])?
        .pop()
        .context("分组已变化")?;
    group["items"] = Value::Array(rows(
        db,
        "SELECT i.id,i.title,i.size,i.modified_ns,d.path,a.subject,a.locator
        FROM suggestion_items a JOIN inventory_items i ON i.id=a.item_id
        JOIN inventory_directories d ON d.id=i.directory_id
        WHERE a.suggestion=? ORDER BY i.title COLLATE NOCASE,i.id",
        [id],
    )?);
    ensure!(
        group["items"].as_array().is_some_and(|r| !r.is_empty()),
        "分组为空"
    );
    Ok(group)
}

pub fn decide(db: &Connection, plan: &Value, accept: bool) -> Result<Option<String>> {
    ensure!(!crate::db::is_demo(db), "演示库只读");
    let id = plan["id"].as_str().context("缺少分组")?;
    let tx = db.unchecked_transaction()?;
    ensure!(review(&tx, id)? == *plan, "建议已变化，请重新核对");
    let mut out = None;
    if accept {
        let record = edit(
            &tx,
            "create",
            &json!({"title":plan["title"],"kind":plan["kind"]}),
        )?;
        let rid = record["id"].as_str().context("档案未创建")?;
        for row in plan["items"].as_array().context("分组为空")? {
            let item = row["id"].as_i64().context("缺少原件")?;
            inventory::locate(&tx, item)?;
            inventory::link(&tx, rid, item)?;
        }
        out = Some(rid.to_owned());
    }
    tx.execute("DELETE FROM suggestions WHERE id=?", [id])?;
    tx.commit()?;
    Ok(out)
}
