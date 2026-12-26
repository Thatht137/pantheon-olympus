use super::{basic_record, filter, neighbors, rows, RECORD};
use anyhow::{bail, Result};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Value};

pub fn shelf(db: &Connection, q: &str) -> Result<Value> {
    let (predicate, args) = filter(q)?;
    let sql = format!(
        "SELECT {RECORD},h.position,h.mark,h.caption,h.symbol,
         (SELECT count(*) FROM inventory_refs a WHERE a.record_id=r.id) AS originals,
         (SELECT min(tag) FROM tags t WHERE t.record_id=r.id) AS theme
         FROM records r LEFT JOIN highlights h ON h.record_id=r.id
         WHERE {predicate} ORDER BY h.position IS NULL,h.position,
         CASE WHEN r.kind='project' THEN 0 WHEN r.kind IN ('study','experiment','paper') THEN 1
              WHEN r.kind IN ('reading','book','note') THEN 2
              WHEN r.kind IN ('exhibit','award','achievement','experience') THEN 3
              ELSE 4 END,r.kind,theme,r.title COLLATE NOCASE,r.id"
    );
    Ok(Value::Array(rows(db, &sql, params_from_iter(args))?))
}

pub fn timeline(db: &Connection, q: &str) -> Result<Value> {
    let (predicate, mut args) = filter(q)?;
    let mut dates = String::new();
    if let Some(year) = q
        .split_whitespace()
        .find_map(|term| term.strip_prefix("year:"))
    {
        args.push(year.to_owned());
        dates = format!(" AND substr(e.date_value,1,4)=?{}", args.len());
    }
    let sql = format!(
        "SELECT {RECORD},e.kind AS event,e.id AS event_id,e.source_id,e.date_value,
            COALESCE(e.precision,'unknown') AS precision,
            (SELECT v.value FROM evidence v WHERE v.id=e.source_id AND v.record_id=r.id AND v.origin='filename') AS source_title,
            COALESCE(substr(e.date_value,1,4),'日期未知') AS 'group',
            COALESCE(e.date_value,'日期未知')||'  '||COALESCE(e.kind,r.kind) AS detail
         FROM records r LEFT JOIN events e ON e.record_id=r.id
         WHERE {predicate} {dates}
         ORDER BY e.date_value IS NULL,e.date_value DESC,r.title,r.id,e.rowid"
    );
    Ok(Value::Array(rows(db, &sql, params_from_iter(args))?))
}

fn tree(db: &Connection, q: &str) -> Result<Value> {
    let (predicate, args) = filter(q)?;
    let sql = format!(
        "WITH paths(record_id,path,state,file_id) AS (
             SELECT rf.record_id,l.path,l.state,l.file_id
             FROM record_files rf JOIN locations l ON l.file_id=rf.file_id
             WHERE l.state <> 'changed'
             UNION ALL SELECT p.record_id,p.path,COALESCE(root.state,'registered'),NULL
             FROM project_paths p LEFT JOIN roots root ON root.path=p.path
             UNION ALL SELECT record_id,path,state,NULL FROM roots
             WHERE path NOT IN (SELECT path FROM project_paths)
         )
         SELECT {RECORD},p.path,p.state,p.file_id,COALESCE(p.path,'未关联路径') AS detail
         FROM records r LEFT JOIN paths p ON r.id=p.record_id
         WHERE {predicate} ORDER BY p.path IS NULL,p.path COLLATE NOCASE,r.title,r.id"
    );
    let mut results = rows(db, &sql, params_from_iter(args))?;
    for item in &mut results {
        let folder = match item["path"].as_str() {
            Some(path) => path
                .rsplit_once(['\\', '/'])
                .map_or(".", |(parent, _)| parent),
            None => "未关联路径",
        };
        item["group"] = folder.into();
    }
    Ok(Value::Array(results))
}

fn museum(db: &Connection, q: &str) -> Result<Value> {
    let (predicate, args) = filter(q)?;
    let sql = format!(
        "SELECT {RECORD}, COALESCE(t.tag,'未分类')||'  '||r.kind AS 'group',
            COALESCE(t.tag,'未分类') AS theme,r.kind AS detail
         FROM records r LEFT JOIN tags t ON t.record_id=r.id WHERE {predicate}
         ORDER BY t.tag IS NULL,t.tag,r.kind,r.title,r.id"
    );
    Ok(Value::Array(rows(db, &sql, params_from_iter(args))?))
}

fn graph(db: &Connection, q: &str, selected: Option<&str>) -> Result<Value> {
    let first;
    let id = match selected {
        Some(id) => id,
        None => {
            let (predicate, args) = filter(q)?;
            let sql = format!(
                "SELECT {RECORD} FROM records r WHERE {predicate}
                          ORDER BY r.kind='file',r.title COLLATE NOCASE,r.id LIMIT 1"
            );
            first = rows(db, &sql, params_from_iter(args))?;
            let Some(item) = first.first() else {
                return Ok(json!([]));
            };
            item["id"].as_str().unwrap()
        }
    };
    let mut center = basic_record(db, id)?;
    center["group"] = "中心".into();
    center["detail"] = "中心".into();
    let mut items = vec![center];
    let Value::Array(edges) = neighbors(db, id)? else {
        unreachable!()
    };
    for mut edge in edges {
        let arrow = if edge["direction"] == "out" {
            "→"
        } else {
            "←"
        };
        edge["group"] = "已确认关联".into();
        edge["detail"] = format!(
            "{} {}",
            arrow,
            edge["relation"].as_str().unwrap_or_default()
        )
        .into();
        items.push(edge);
    }
    Ok(Value::Array(items))
}

pub fn view(db: &Connection, name: &str, q: &str, selected: Option<&str>) -> Result<Value> {
    match name {
        "tree" => tree(db, q),
        "museum" => museum(db, q),
        "timeline" => timeline(db, q),
        "graph" => graph(db, q, selected),
        _ => bail!("视图应为 tree、museum、timeline 或 graph"),
    }
}
