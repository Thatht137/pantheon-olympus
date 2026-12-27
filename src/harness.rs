use crate::{catalog, files};
use anyhow::{bail, ensure, Context, Result};
use clap::Subcommand;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

mod protocol;
#[cfg(test)]
mod tests;

pub use protocol::serve;

#[derive(Subcommand)]
pub enum Action {
    #[command(about = "预览本次提供给 MCP 客户端的材料，逐次确认")]
    Share {
        #[arg(value_parser=["record","file","text","excerpt"])]
        kind: String,
        id: String,
    },
    #[command(about = "查看本地交接队列")]
    List,
    #[command(about = "撤回单项或放弃建议")]
    Revoke { token: String },
    #[command(about = "预览一条建议，确认后更新档案")]
    Review { token: String },
}

fn local(db: &Connection) -> Result<()> {
    ensure!(
        db.prepare("SELECT 1 FROM settings WHERE key='mode' AND value='local'")?
            .exists([])?,
        "工作区未启用本地档案"
    );
    Ok(())
}

fn clean(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    !value.trim().is_empty()
        && !files::sensitive(value.as_bytes())
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && !value.contains(['\\', '/'])
        && !"ghp_ github_pat_ sk-proj- secret= api_key 密码 私钥 身份证 护照 银行卡"
            .split_ascii_whitespace()
            .any(|s| lower.contains(s))
}

// 同一份正文可能同时收在多份档案里。
fn check_file(db: &Connection, file: &str) -> Result<()> {
    let blocked: bool = db.query_row(
        "WITH owners AS (
            SELECT record_id FROM record_files WHERE file_id=?1
            UNION SELECT record_id FROM evidence WHERE file_id=?1
            UNION SELECT root.record_id FROM locations l JOIN roots root ON root.id=l.root_id
                WHERE l.file_id=?1 AND l.state!='changed'
            UNION SELECT a.record_id FROM locations l JOIN inventory_refs a
                ON l.path=rtrim(a.directory,'/\\')||?2||a.title
                WHERE l.file_id=?1 AND l.state!='changed'
        )
        SELECT EXISTS(SELECT 1 FROM owners o JOIN restricted_records r ON r.id=o.record_id)",
        params![file, std::path::MAIN_SEPARATOR_STR],
        |r| r.get(0),
    )?;
    ensure!(!blocked, "关联档案限定本地");
    Ok(())
}

fn material(db: &Connection, kind: &str, id: &str) -> Result<Value> {
    local(db)?;
    let mut data = match kind {
        "file" if id.contains(',') => {
            let ids = id.split(',').collect::<Vec<_>>();
            ensure!(ids.len() <= 25, "每次至多选择 25 项");
            let mut found = std::collections::HashSet::new();
            let mut items = Vec::new();
            for item in ids {
                ensure!(found.insert(item), "重复项目");
                items.push(material(db, "file", item)?);
            }
            json!({"name":format!("{}  ×{}",value(&items[0],"name")?,items.len()),"files":items})
        }
        "file" | "excerpt" => {
            let item = id.parse::<i64>()?;
            ensure!(item > 0 && id == item.to_string(), "文件编号无效");
            let (name,size,blocked,file):(String,i64,bool,Option<String>) = db.query_row(
                "SELECT i.title,i.size,EXISTS(
                    SELECT 1 FROM inventory_refs a JOIN restricted_records r ON r.id=a.record_id
                    WHERE a.source_id=d.source_id AND a.directory=d.path AND a.title=i.title) OR EXISTS(SELECT 1 FROM suggestion_items b WHERE b.item_id=i.id),
                    (SELECT file_id FROM locations l WHERE l.path=rtrim(d.path,'/\\')||?2||i.title
                     AND l.state!='changed')
                  FROM inventory_items i JOIN inventory_directories d ON d.id=i.directory_id WHERE i.id=?1",
                params![item,std::path::MAIN_SEPARATOR_STR], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
            ensure!(!blocked, "请先在关联档案按 g 开启逐次询问");
            ensure!(clean(&name) && !name.starts_with('.'), "文件未获授权");
            if let Some(file) = file {
                check_file(db, &file)?;
            }
            if kind == "excerpt" {
                let text = files::inventory::excerpt(db, item)?
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                ensure!(clean(&text), "摘录含路径、敏感字段或控制字符");
                json!({"name":name,"bytes":size,"excerpt":text})
            } else {
                json!({"name":name,"bytes":size})
            }
        }
        "record" | "text" => {
            let (title, kind): (String, String) = db
                .query_row(
                    "SELECT r.title,r.kind FROM records r WHERE r.id=? AND r.privacy='request'
                AND NOT EXISTS(SELECT 1 FROM restricted_records b WHERE b.id=r.id)",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .context("请先为档案开启逐次询问，私密档案和专栏保持本地")?;
            ensure!(clean(&title) && clean(&kind), "标题含路径或敏感字段");
            let mut stmt=db.prepare("SELECT e.field,e.value FROM evidence e WHERE e.record_id=? AND
                e.review_state='verified' AND e.origin='manual' AND e.file_id IS NULL AND NOT EXISTS(
                SELECT 1 FROM evidence c WHERE c.record_id=e.record_id AND c.field=e.field AND c.value<>e.value)
                ORDER BY e.rowid LIMIT 12")?;
            let mut facts = vec![];
            for row in stmt.query_map([id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                let (field, value) = row?;
                ensure!(clean(&field) && clean(&value), "请移除敏感字段或路径");
                facts.push(json!({"field":field,"value":value}));
            }
            json!({"title":title,"kind":kind,"facts":facts})
        }
        _ => bail!("材料类型无效"),
    };
    if kind == "text" {
        let mut q = db.prepare(
            "SELECT f.id,substr(f.body,1,2048) FROM record_files rf JOIN files f ON f.id=rf.file_id
             WHERE rf.record_id=? AND f.extraction_state='indexed' AND f.body!=''
             AND EXISTS(SELECT 1 FROM locations l WHERE l.file_id=f.id AND l.state='available')
             LIMIT 2",
        )?;
        let snippets = q
            .query_map([id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ensure!(snippets.len() == 1, "请选择仅有一份已索引正文的档案");
        check_file(db, &snippets[0].0)?;
        let text = snippets[0]
            .1
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        ensure!(clean(&text), "摘录含路径或敏感内容");
        data["excerpt"] = text.into();
    }
    ensure!(serde_json::to_vec(&data)?.len() <= 12288, "单次材料过长");
    Ok(data)
}

fn digest(data: &Value) -> String {
    format!("{:x}", Sha256::digest(data.to_string().as_bytes()))
}

pub fn preview(db: &Connection, kind: &str, id: &str) -> Result<Value> {
    let data = material(db, kind, id)?;
    Ok(json!({"kind":kind,"id":id,"content":data,"destination":"MCP stdio","minutes":15,"uses":1}))
}

fn value<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    data[key].as_str().context("参数不完整")
}

pub fn approve(db: &Connection, plan: &Value) -> Result<Value> {
    let tx = db.unchecked_transaction()?;
    let kind = value(plan, "kind")?;
    let id = value(plan, "id")?;
    ensure!(preview(&tx, kind, id)? == *plan, "材料已变化");
    let token = Uuid::new_v4().to_string();
    tx.execute(
        "DELETE FROM handoffs WHERE state!='proposed' AND expires<=unixepoch()",
        [],
    )?;
    tx.execute(
        "INSERT INTO handoffs(token,kind,target,digest,expires) VALUES(?,?,?,?,unixepoch()+900)",
        params![token, kind, id, digest(&plan["content"])],
    )
    .context("该项已在交接队列中")?;
    tx.commit()?;
    Ok(json!({"token":token,"uses":1}))
}

pub fn queue(db: &Connection) -> Result<Vec<Value>> {
    local(db)?;
    let mut q = db.prepare(
        "SELECT token,kind,target,state,suggestion FROM handoffs
        WHERE expires>unixepoch() OR state='proposed' ORDER BY rowid",
    )?;
    let mut result = Vec::new();
    let mut rows = q.query([])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(1)?;
        let id: String = row.get(2)?;
        let brief = match kind.as_str() {
            "excerpt" => "file",
            "text" => "record",
            _ => &kind,
        };
        let data = material(db, brief, &id).ok();
        let name = data
            .as_ref()
            .and_then(|d| d["title"].as_str().or_else(|| d["name"].as_str()))
            .unwrap_or("不可用");
        let suggestion = row
            .get::<_, Option<String>>(4)?
            .map(|s| serde_json::from_str::<Value>(&s))
            .transpose()?;
        result.push(
            json!({"token":row.get::<_,String>(0)?,"kind":kind,"name":name,
            "state":row.get::<_,String>(3)?,"suggestion":suggestion}),
        );
    }
    Ok(result)
}

pub fn revoke(db: &Connection, token: &str) -> Result<Value> {
    local(db)?;
    let removed = db.execute("DELETE FROM handoffs WHERE token=?", [token])?;
    Ok(json!({"removed":removed}))
}

fn collect(db: &Connection, query: &str, limit: usize) -> Result<Value> {
    local(db)?;
    let tx = db.unchecked_transaction()?;
    let mut result = vec![];
    {
        let mut q = tx.prepare(
            "SELECT token,kind,target,digest FROM handoffs
             WHERE state='ready' AND expires>unixepoch() ORDER BY rowid",
        )?;
        let mut rows = q.query([])?;
        let query = query.to_lowercase();
        while let Some(r) = rows.next()? {
            let (token, kind, id, hash): (String, String, String, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            let Ok(data) = material(&tx, &kind, &id) else {
                continue;
            };
            let terms = data.to_string().to_lowercase();
            if digest(&data) != hash || !query.split_whitespace().all(|word| terms.contains(word)) {
                continue;
            }
            result.push(json!({"ticket":token,"source":kind,"content":data}));
            if result.len() == limit {
                break;
            }
        }
    }
    for entry in &result {
        let n=tx.execute("UPDATE handoffs SET state='sent' WHERE token=? AND state='ready' AND expires>unixepoch()",
            [value(entry,"ticket")?])?;
        ensure!(n == 1, "授权已失效");
    }
    tx.commit()?;
    Ok(json!({"materials":result}))
}

fn authorized(db: &Connection, token: &str, delivered: bool) -> Result<Value> {
    let (kind, target, hash): (String, String, String) = db
        .query_row(
            "SELECT kind,target,digest FROM handoffs WHERE token=?1
            AND ((state='sent' AND expires>unixepoch()) OR (?2 AND state='proposed'))",
            params![token, delivered],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .context("交接已失效")?;
    let data = material(db, &kind, &target)?;
    ensure!(digest(&data) == hash, "材料已变化");
    Ok(
        json!({"kind":kind,"target":target,"name":data["title"].as_str().or_else(||data["name"].as_str())}),
    )
}

fn category(data: &Value) -> Result<&str> {
    let kind = value(data, "category")?;
    ensure!(
        matches!(
            kind,
            "study" | "experiment" | "book" | "reading" | "exhibit" | "map" | "note" | "idea"
        ),
        "分类无效"
    );
    Ok(kind)
}

fn assignments(args: &Value, n: usize) -> Result<&[Value]> {
    let groups = args["groups"].as_array().context("缺少分组")?;
    ensure!(!groups.is_empty() && groups.len() <= n, "分组数量无效");
    let mut seen = std::collections::HashSet::new();
    for group in groups {
        ensure!(
            group.as_object().is_some_and(|x| x.len() == 3),
            "分组字段无效"
        );
        let title = value(group, "title")?;
        ensure!(clean(title) && title.chars().count() <= 160, "分组名无效");
        category(group)?;
        let indices = group["files"].as_array().context("缺少文件序号")?;
        ensure!(!indices.is_empty() && indices.len() <= n, "文件数量无效");
        for index in indices {
            let i = index.as_u64().context("序号无效")?;
            ensure!(
                (1..=n as u64).contains(&i) && seen.insert(i),
                "文件序号重复或越界"
            );
        }
    }
    Ok(groups)
}

fn check(db: &Connection, args: &Value, pending: bool) -> Result<Value> {
    let source = authorized(db, value(args, "ticket")?, pending)?;
    let action = value(args, "action")?;
    let text = value(args, "value")?;
    ensure!(
        clean(text) && text.chars().count() <= 160,
        "建议过长或含敏感字段"
    );
    let mut plan = json!({"source":source,"suggestion":args});
    let file = matches!(value(&plan["source"], "kind")?, "file" | "excerpt");
    match action {
        "tag" | "alias" | "note" if !file => {}
        "classify" if file => {
            category(args)?;
        }
        "organize" if file && value(&plan["source"], "target")?.contains(',') => {}
        "attach" | "link" if (action == "attach") == file => {
            let dest = authorized(db, value(args, "to")?, true)?;
            ensure!(
                matches!(value(&dest, "kind")?, "record" | "text")
                    && (file || dest["target"] != plan["source"]["target"]),
                "关联对象无效"
            );
            plan["destination"] = dest;
        }
        _ => bail!("不支持的操作"),
    }
    if file && value(&plan["source"], "target")?.contains(',') {
        let group = material(db, "file", value(&plan["source"], "target")?)?;
        plan["files"] = group["files"].clone();
        if action == "organize" {
            let count = plan["files"].as_array().context("文件组无效")?.len();
            for bucket in assignments(args, count)? {
                for n in bucket["files"].as_array().unwrap() {
                    let row = &mut plan["files"][n.as_u64().unwrap() as usize - 1];
                    row["group"] = bucket["title"].clone();
                    row["category"] = bucket["category"].clone();
                }
            }
        }
    }
    let valid = args
        .as_object()
        .context("建议格式无效")?
        .keys()
        .all(|k| match k.as_str() {
            "action" | "ticket" | "value" => true,
            "category" => action == "classify",
            "groups" => action == "organize",
            "to" => matches!(action, "attach" | "link"),
            _ => false,
        });
    ensure!(valid, "包含多余参数");
    Ok(plan)
}

fn propose(db: &Connection, args: &Value) -> Result<Value> {
    let tx = db.unchecked_transaction()?;
    check(&tx, args, false)?;
    let n = tx.execute(
        "UPDATE handoffs SET state='proposed',suggestion=? WHERE token=?
        AND state='sent' AND expires>unixepoch()",
        params![args.to_string(), value(args, "ticket")?],
    )?;
    ensure!(n == 1, "交接已失效");
    tx.commit()?;
    Ok(json!({"queued":true}))
}

pub fn review(db: &Connection, token: &str) -> Result<Value> {
    let encoded: String = db
        .query_row(
            "SELECT suggestion FROM handoffs WHERE token=? AND state='proposed'",
            [token],
            |r| r.get(0),
        )
        .optional()?
        .context("没有待审建议")?;
    let args: Value = serde_json::from_str(&encoded)?;
    ensure!(value(&args, "ticket")? == token, "建议不匹配");
    check(db, &args, true)
}

pub fn apply(db: &Connection, plan: &Value) -> Result<Value> {
    let args = &plan["suggestion"];
    let token = value(args, "ticket")?;
    let tx = db.unchecked_transaction()?;
    ensure!(review(&tx, token)? == *plan, "建议或材料已变化");
    let id = value(&plan["source"], "target")?;
    let text = value(args, "value")?;
    let destination = || value(&plan["destination"], "target");
    let link_files = |record: &str| -> Result<()> {
        for item in id.split(',') {
            files::inventory::link(&tx, record, item.parse()?)?;
        }
        Ok(())
    };
    let result = match value(args, "action")? {
        "tag" => catalog::edit(&tx, "tag", &json!({"record_id":id,"tag":text}))?,
        "alias" => catalog::edit(&tx, "alias", &json!({"record_id":id,"alias":text}))?,
        "note" => catalog::edit(
            &tx,
            "evidence",
            &json!({"record_id":id,"field":"整理建议","value":text,"origin":"model","review_state":"pending"}),
        )?,
        "link" => catalog::edit(
            &tx,
            "link",
            &json!({"from_id":id,"relation":text,"to_id":destination()?,"origin":"model","confirmed":true}),
        )?,
        "attach" => {
            let dest = destination()?;
            link_files(dest)?;
            json!({"id":dest})
        }
        "organize" => {
            let ids = id.split(',').collect::<Vec<_>>();
            let mut records = vec![];
            for group in assignments(args, ids.len())? {
                let record = catalog::edit(
                    &tx,
                    "create",
                    &json!({"kind":group["category"],"title":group["title"]}),
                )?;
                for index in group["files"].as_array().unwrap() {
                    let item = ids[index.as_u64().unwrap() as usize - 1].parse()?;
                    files::inventory::link(&tx, value(&record, "id")?, item)?;
                }
                records.push(record);
            }
            json!({"groups":records})
        }
        "classify" => {
            let record = catalog::edit(
                &tx,
                "create",
                &json!({"kind":args["category"],"title":text}),
            )?;
            link_files(value(&record, "id")?)?;
            record
        }
        _ => bail!("建议无效"),
    };
    tx.execute("DELETE FROM handoffs WHERE token=?", [token])?;
    tx.commit()?;
    Ok(result)
}

pub fn run(db: &Connection, action: Action) -> Result<Value> {
    use Action::*;
    match action {
        Share { kind, id } => {
            let plan = preview(db, &kind, &id)?;
            if crate::confirm(&plan)? {
                return approve(db, &plan);
            }
        }
        Review { token } => {
            let plan = review(db, &token)?;
            if crate::confirm(&plan)? {
                return apply(db, &plan);
            }
        }
        List => return Ok(json!({"items":queue(db)?})),
        Revoke { token } => return revoke(db, &token),
    }
    Ok(json!({"cancelled":true}))
}
