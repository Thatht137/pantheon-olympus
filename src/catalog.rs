pub mod drafts;
mod edit;
mod report;
#[cfg(test)]
mod tests;
mod views;

pub use edit::edit;
pub use report::{ask, export};
pub use views::{shelf, timeline, view};

use anyhow::{bail, ensure, Context, Result};
use chrono::NaiveDate;
use rusqlite::{params_from_iter, types::Value as SqlValue, Connection, Params};
use serde_json::{json, Value};

const RECORD: &str =
    "r.id, r.kind, r.title, r.summary, r.status, r.number, r.version, r.prefix, r.privacy";

pub(crate) fn rows(db: &Connection, sql: &str, args: impl Params) -> Result<Vec<Value>> {
    let mut stmt = db.prepare_cached(sql)?;
    let keys: Vec<_> = stmt.column_names().into_iter().map(str::to_owned).collect();
    let mut cursor = stmt.query(args)?;
    let mut output = Vec::new();
    while let Some(row) = cursor.next()? {
        let mut item = serde_json::Map::new();
        for (i, key) in keys.iter().enumerate() {
            let value = match row.get(i)? {
                SqlValue::Null => Value::Null,
                SqlValue::Integer(n) => n.into(),
                SqlValue::Real(n) => n.into(),
                SqlValue::Text(s) => s.into(),
                SqlValue::Blob(_) => bail!("档案查询不能读取二进制字段"),
            };
            item.insert(key.clone(), value);
        }
        output.push(Value::Object(item));
    }
    Ok(output)
}

fn valid_year(year: &str) -> bool {
    year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()) && year != "0000"
}

fn date_precision(date: &str) -> Result<&'static str> {
    if date.is_empty() || date == "unknown" {
        return Ok("unknown");
    }
    if valid_year(date) {
        return Ok("year");
    }
    if date.len() == 10
        && date.get(..4).is_some_and(valid_year)
        && NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok_and(|d| d.to_string() == date)
    {
        return Ok("day");
    }
    bail!("日期应为 YYYY、YYYY-MM-DD 或 unknown");
}

// 所有输入单独绑定，子串中的 % 和 _ 按原文检索。
fn filter(q: &str) -> Result<(String, Vec<String>)> {
    let mut clauses = vec!["1".to_owned()];
    let mut args = Vec::new();
    for token in q.split_whitespace() {
        let (key, value) = token.split_once(':').unwrap_or(("", token));
        let param = format!("?{}", args.len() + 1);
        let clause = match key {
            "type" => format!("r.kind = {param} COLLATE NOCASE"),
            "status" => format!("r.status = {param} COLLATE NOCASE"),
            "tag" => {
                format!("r.id IN (SELECT record_id FROM tags WHERE tag = {param} COLLATE NOCASE)")
            }
            "year" => {
                ensure!(valid_year(value), "年份应为 YYYY");
                format!("r.id IN (SELECT record_id FROM events WHERE precision <> 'unknown' AND substr(date_value,1,4) = {param})")
            }
            _ => {
                args.push(token.to_ascii_lowercase());
                clauses.push(format!(
                    "r.id IN (
                    SELECT id FROM records WHERE instr(lower(title),{param}) OR instr(lower(summary),{param})
                    UNION ALL SELECT record_id FROM aliases WHERE instr(lower(alias),{param})
                    UNION ALL SELECT record_id FROM project_paths WHERE instr(lower(path),{param})
                    UNION ALL SELECT record_id FROM tags WHERE instr(lower(tag),{param})
                    UNION ALL SELECT record_id FROM evidence WHERE instr(lower(value),{param})
                    UNION ALL SELECT record_id FROM inventory_refs WHERE instr(lower(title),{param})
                    UNION ALL SELECT rf.record_id FROM record_files rf JOIN files f ON f.id=rf.file_id
                      WHERE instr(lower(f.body),{param})
                    UNION ALL SELECT rf.record_id FROM locations l JOIN record_files rf ON rf.file_id=l.file_id
                      WHERE l.state<>'changed' AND instr(lower(l.path),{param})
                    )"
                ));
                continue;
            }
        };
        ensure!(!value.is_empty(), "{key} 筛选值不能为空");
        args.push(value.to_owned());
        clauses.push(clause);
    }
    Ok((clauses.join(" AND "), args))
}

pub fn search(db: &Connection, q: &str) -> Result<Value> {
    let (predicate, args) = filter(q)?;
    let sql = format!(
        "SELECT {RECORD} FROM records r WHERE {predicate}
         ORDER BY r.kind='file', r.title COLLATE NOCASE, r.id"
    );
    Ok(Value::Array(rows(db, &sql, params_from_iter(args))?))
}

pub fn get_evidence(db: &Connection, id: &str) -> Result<Value> {
    Ok(Value::Array(rows(
        db,
        "SELECT e.id,e.record_id,e.field,e.value,e.file_id,e.locator,e.origin,e.review_state,
            EXISTS(SELECT 1 FROM evidence c WHERE c.record_id=e.record_id
                   AND c.field=e.field AND c.value<>e.value) AS conflict
         FROM evidence e WHERE e.record_id=?1
         ORDER BY e.review_state='verified' DESC,e.origin='manual' DESC,e.field,e.id",
        [id],
    )?))
}

pub fn neighbors(db: &Connection, id: &str) -> Result<Value> {
    let sql = format!(
        "SELECT {RECORD},l.relation,l.origin,
            CASE WHEN l.from_id=?1 THEN 'out' ELSE 'in' END AS direction
         FROM links l JOIN records r ON r.id=CASE WHEN l.from_id=?1 THEN l.to_id ELSE l.from_id END
         WHERE (l.from_id=?1 OR l.to_id=?1) AND l.confirmed=1
         ORDER BY l.relation,r.title,r.id"
    );
    Ok(Value::Array(rows(db, &sql, [id])?))
}

fn basic_record(db: &Connection, id: &str) -> Result<Value> {
    let sql = format!("SELECT {RECORD},r.created_at,r.updated_at FROM records r WHERE r.id=?1");
    rows(db, &sql, [id])?.pop().context("未找到档案")
}

pub fn get_record(db: &Connection, id: &str) -> Result<Value> {
    let mut item = basic_record(db, id)?;
    for (table, field) in [("tags", "tag"), ("aliases", "alias")] {
        let sql = format!("SELECT {field} FROM {table} WHERE record_id=?1 ORDER BY {field}");
        let mut stmt = db.prepare_cached(&sql)?;
        let labels = stmt
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        item[table] = json!(labels);
    }
    item["events"] = Value::Array(rows(
        db,
        "SELECT id,kind,date_value,precision,source_id FROM events WHERE record_id=?1
         ORDER BY precision='unknown',date_value DESC,rowid DESC",
        [id],
    )?);
    item["originals"] = db
        .query_row(
            "SELECT count(*) FROM inventory_refs WHERE record_id=?",
            [id],
            |row| row.get::<_, i64>(0),
        )?
        .into();
    if item["originals"] != 0 {
        item["samples"] = Value::Array(rows(
            db, "SELECT title FROM inventory_refs WHERE record_id=? ORDER BY title COLLATE NOCASE LIMIT 4", [id]
        )?);
    }
    item["evidence"] = get_evidence(db, id)?;
    item["neighbors"] = neighbors(db, id)?;
    item["paths"] = Value::Array(rows(
        db,
        "SELECT path,is_git FROM project_paths WHERE record_id=?1 ORDER BY path",
        [id],
    )?);
    item["roots"] = Value::Array(rows(
        db,
        "SELECT path,state FROM roots WHERE record_id=?1 ORDER BY path",
        [id],
    )?);
    item["files"] = Value::Array(rows(db,
        "SELECT f.id,f.content_hash,f.size,f.media_type,f.extraction_state,l.path,l.state,
            x.method,x.pages,x.language,x.engine,
            CASE WHEN f.extraction_state='indexed' THEN '正文已索引' ELSE '正文未索引' END AS text_state
         FROM record_files rf JOIN files f ON f.id=rf.file_id
         LEFT JOIN locations l ON l.file_id=f.id
         LEFT JOIN extractions x ON x.file_id=f.id
         WHERE rf.record_id=?1 ORDER BY l.state='available' DESC,l.path", [id])?);
    Ok(item)
}
