use super::{basic_record, date_precision};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use uuid::Uuid;

fn field<'a>(data: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match &data[key] {
        Value::Null => Ok(None),
        Value::String(value) => Ok(Some(value.trim())),
        _ => bail!("{key} 应为字符串"),
    }
}

fn required<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    field(data, key)?
        .filter(|s| !s.is_empty())
        .with_context(|| format!("缺少 {key}"))
}

fn event(db: &Connection, id: &str, kind: &str, data: &Value) -> Result<String> {
    let key = Uuid::new_v4().to_string();
    let date = field(data, "date_value")?.unwrap_or("");
    let precision = date_precision(date)?;
    if let Some(unit) = field(data, "precision")? {
        ensure!(precision == unit, "事件日期与精度不一致");
    }
    let source = field(data, "source_id")?;
    if let Some(evidence) = source {
        let valid: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM evidence WHERE record_id=?1 AND id=?2)",
            [id, evidence],
            |r| r.get(0),
        )?;
        ensure!(valid, "事件证据不属于此档案");
    }
    db.execute("INSERT INTO events(id,record_id,kind,date_value,precision,source_id) VALUES(?1,?2,?3,?4,?5,?6)",
        params![key,id,kind,(precision!="unknown").then_some(date),precision,source])?;
    Ok(key)
}

fn save(db: &Connection, data: &Value, create: bool) -> Result<Value> {
    let id = if create {
        Uuid::new_v4().to_string()
    } else {
        required(data, "id")?.to_owned()
    };
    let old = if create {
        Value::Null
    } else {
        basic_record(db, &id)?
    };
    let mut record = old.clone();
    for key in [
        "title", "kind", "status", "summary", "prefix", "version", "number",
    ] {
        if let Some(value) = data.get(key) {
            record[key] = value.clone();
        }
    }
    let kind = required(&record, "kind")?;
    let title = required(&record, "title")?;
    let summary = field(&record, "summary")?.unwrap_or("");
    let status = field(&record, "status")?.unwrap_or("active");
    let prefix = field(&record, "prefix")?;
    let version = field(&record, "version")?;
    let number = if record["number"].is_null() {
        None
    } else {
        Some(
            record["number"]
                .as_u64()
                .filter(|&n| n <= i64::MAX as u64)
                .context("项目编号应为非负整数")? as i64,
        )
    };
    ensure!(
        (kind == "file") == (old["kind"] == "file"),
        "文件档案由索引创建，不能更改类型"
    );
    ensure!(
        matches!(
            status,
            "incubating" | "planned" | "active" | "paused" | "completed" | "archived"
        ),
        "状态无效"
    );
    ensure!(
        matches!(prefix, None | Some("IDEA" | "EXP" | "PROTO")),
        "临时前缀无效"
    );
    ensure!(
        old["number"].is_null() || old["number"] == record["number"],
        "已授予的编号不能更改或回收"
    );
    ensure!(
        number.is_none() || kind == "project",
        "只有正式项目可分配编号"
    );
    if let Some(n) = number {
        let occupied: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM records WHERE number=?1 AND id<>?2)",
            params![n, id],
            |r| r.get(0),
        )?;
        ensure!(!occupied, "编号 {n:02} 已授予其他项目");
    }
    let args = params![id, kind, title, summary, status, number, prefix, version];
    if create {
        db.execute(
            "INSERT INTO records(id,kind,title,summary,status,number,prefix,version)
                    VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            args,
        )?;
    } else {
        db.execute(
            "UPDATE records SET kind=?2,title=?3,summary=?4,status=?5,number=?6,prefix=?7,
                    version=?8,updated_at=CURRENT_TIMESTAMP WHERE id=?1",
            args,
        )?;
    }
    if (kind == "project" && old["kind"] != "project") || (!create && old["status"] != status) {
        event(db, &id, status, data)?;
    }
    basic_record(db, &id)
}

fn attach(db: &Connection, id: &str, file: &str) -> Result<()> {
    db.execute(
        "INSERT INTO record_files(record_id,file_id) VALUES(?1,?2) ON CONFLICT DO NOTHING",
        [id, file],
    )?;
    Ok(())
}

fn evidence(db: &Connection, id: &str, data: &Value) -> Result<String> {
    let review = field(data, "review_state")?.unwrap_or("pending");
    ensure!(
        matches!(review, "pending" | "verified" | "stale"),
        "证据审核状态无效"
    );
    if let Some(key) = field(data, "id")? {
        let n = db.execute(
            "UPDATE evidence SET review_state=?1 WHERE id=?2 AND record_id=?3",
            [review, key, id],
        )?;
        ensure!(n == 1, "未找到此档案中的证据");
        return Ok(key.to_owned());
    }
    let key = Uuid::new_v4().to_string();
    let file = field(data, "file_id")?;
    if let Some(file) = file {
        attach(db, id, file)?;
    }
    let origin = field(data, "origin")?.unwrap_or("manual");
    ensure!(
        matches!(origin, "manual" | "ocr" | "model" | "review"),
        "来源类型无效"
    );
    db.execute(
        "INSERT INTO evidence(id,record_id,field,value,file_id,locator,origin,review_state)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            key,
            id,
            required(data, "field")?,
            required(data, "value")?,
            file,
            field(data, "locator")?.unwrap_or(""),
            origin,
            review
        ],
    )?;
    Ok(key)
}

fn change(db: &Connection, action: &str, data: &Value) -> Result<Value> {
    if matches!(action, "create" | "update") {
        return save(db, data, action == "create");
    }
    let id = required(
        data,
        if action == "link" {
            "from_id"
        } else {
            "record_id"
        },
    )?;
    let mut result = json!({"id":id});
    match action {
        "tag" | "alias" => {
            let table = if action == "tag" { "tags" } else { "aliases" };
            let sql = if data["remove"] == true {
                format!("DELETE FROM {table} WHERE record_id=?1 AND {action}=?2")
            } else {
                format!(
                    "INSERT INTO {table}(record_id,{action}) VALUES(?1,?2) ON CONFLICT DO NOTHING"
                )
            };
            db.execute(&sql, [id, required(data, action)?])?;
        }
        "event" => result["event_id"] = event(db, id, required(data, "kind")?, data)?.into(),
        "evidence" => result["evidence_id"] = evidence(db, id, data)?.into(),
        "attach" => attach(db, id, required(data, "file_id")?)?,
        "link" => {
            let to = required(data, "to_id")?;
            ensure!(id != to, "不能关联档案自身");
            let origin = field(data, "origin")?.unwrap_or("manual");
            let confirmed = data["confirmed"].as_bool().unwrap_or(origin == "manual");
            db.execute("INSERT INTO links(from_id,relation,to_id,origin,confirmed) VALUES(?1,?2,?3,?4,?5)
                        ON CONFLICT(from_id,relation,to_id) DO UPDATE SET confirmed=excluded.confirmed",
                        params![id,required(data,"relation")?,to,origin,confirmed])?;
        }
        _ => bail!("未知编辑操作"),
    }
    let updated = db.execute(
        "UPDATE records SET updated_at=CURRENT_TIMESTAMP WHERE id=?1",
        [id],
    )?;
    ensure!(updated == 1, "未找到档案");
    Ok(result)
}

pub fn edit(db: &Connection, action: &str, data: &Value) -> Result<Value> {
    if !db.is_autocommit() {
        return change(db, action, data);
    }
    let tx = db.unchecked_transaction()?;
    let result = change(&tx, action, data)?;
    tx.commit()?;
    Ok(result)
}
