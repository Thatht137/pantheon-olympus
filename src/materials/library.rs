use super::*;
use std::path::PathBuf;

pub fn branches(db: &Connection, mode: usize) -> Result<Vec<Value>> {
    let sql=match mode{
        0=>"SELECT path AS id,path AS title,0 AS virtual FROM roots
            UNION SELECT path,path,0 FROM inventory_sources ORDER BY 1 COLLATE NOCASE",
        1=>"SELECT id,title,1 AS virtual FROM records WHERE kind='project' ORDER BY title COLLATE NOCASE",
        2=>"SELECT DISTINCT substr(date_value,1,4) AS id,substr(date_value,1,4) AS title,2 AS virtual FROM events WHERE date_value IS NOT NULL ORDER BY 1 DESC",
        _=>"SELECT DISTINCT kind AS id,kind AS title,3 AS virtual FROM records ORDER BY kind",
    };
    rows(db, sql, [])
}

fn directory(db: &Connection, root: &str, path: &str) -> Result<Vec<Value>> {
    let separator = if path.contains('\\') { "\\" } else { "/" };
    let prefix = format!("{}{separator}", path.trim_end_matches(['\\', '/']));
    let names=rows(db,"WITH entries(tail) AS (
        SELECT substr(l.path,length(?2)+1) FROM locations l JOIN roots r ON r.id=l.root_id
          WHERE r.path=?1 AND substr(l.path,1,length(?2))=?2 UNION ALL
        SELECT substr(d.path,length(?2)+1)||?3 FROM inventory_directories d JOIN inventory_sources s ON s.id=d.source_id
          WHERE s.path=?1 AND substr(d.path,1,length(?2))=?2
        )
        SELECT DISTINCT substr(tail,1,instr(tail,?3)-1) AS title FROM entries
        WHERE instr(tail,?3)>1 ORDER BY title COLLATE NOCASE,title",[root,&prefix,separator])?;
    let mut list=names.iter().map(|row|{
        let name=field(row,"title");
        json!({"id":format!("dir:{prefix}{name}"),"title":name,"kind":"directory","path":format!("{prefix}{name}")})
    }).collect::<Vec<_>>();
    let mut docs=rows(db,"SELECT f.id,f.id AS file_id,l.path,l.state,l.last_seen,l.mtime_ns,f.extraction_state,f.size,
        'file' AS kind,substr(l.path,length(?2)+1) AS title
        FROM locations l JOIN roots r ON r.id=l.root_id JOIN files f ON l.file_id=f.id
        WHERE r.path=?1 AND substr(l.path,1,length(?2))=?2 AND instr(substr(l.path,length(?2)+1),?3)=0
        ORDER BY l.path,l.state='available' DESC",[root,&prefix,separator])?;
    let mut metadata=rows(db,"SELECT i.id AS item_id,'item:'||i.id AS id,i.title,i.size,d.path AS directory,
        i.modified_ns AS mtime_ns,s.updated_at AS last_seen,'metadata' AS state,'file' AS kind
        FROM inventory_directories d JOIN inventory_sources s ON d.source_id=s.id
        JOIN inventory_items i ON i.directory_id=d.id WHERE s.path=?1 AND (d.path=?2 OR s.kind='file')",
        [root,path])?;
    let known: std::collections::HashSet<_> =
        docs.iter().map(|v| field(v, "path").to_owned()).collect();
    for row in &mut metadata {
        row["path"] = json!(PathBuf::from(field(row, "directory")).join(field(row, "title")));
    }
    docs.extend(
        metadata
            .into_iter()
            .filter(|r| !known.contains(field(r, "path"))),
    );
    docs.sort_by_cached_key(|r| field(r, "title").to_lowercase());
    list.extend(docs);
    Ok(list)
}

fn branches_matching(db: &Connection, root: &str, path: &str, q: &str) -> Result<Vec<Value>> {
    if root == path
        && db
            .prepare("SELECT 1 FROM inventory_sources WHERE path=? AND kind='file'")?
            .exists([root])?
    {
        let mut entries = directory(db, root, path)?;
        entries.retain(|r| field(r, "title").to_lowercase().contains(&q.to_lowercase()));
        return Ok(entries);
    }
    let sep = if path.contains('\\') { "\\" } else { "/" };
    let prefix = format!("{}{sep}", path.trim_end_matches(['\\', '/']));
    let docs=rows(db,"SELECT l.file_id AS id,l.file_id,l.path,l.state,l.last_seen,l.mtime_ns,f.extraction_state,f.size,'file' AS kind
        FROM roots r JOIN locations l ON r.id=l.root_id JOIN files f ON f.id=l.file_id
        WHERE r.path=?1 AND l.state!='changed' AND substr(l.path,1,length(?2))=?2
        AND instr(lower(substr(l.path,length(?2)+1)),lower(?3)) ORDER BY l.state='available' DESC",
        [root,&prefix,q])?;
    let names = rows(
        db,
        "SELECT i.id AS item_id,'item:'||i.id AS id,i.title,i.size,d.path AS directory,
        i.modified_ns AS mtime_ns,s.updated_at AS last_seen,'metadata' AS state,'file' AS kind
        FROM inventory_directories d JOIN inventory_sources s ON d.source_id=s.id
        JOIN inventory_items i ON i.directory_id=d.id WHERE s.path=?1
        AND (d.path=?2 OR substr(d.path,1,length(?3))=?3 OR s.kind='file')
        AND instr(lower(substr(d.path||?4||i.title,length(?3)+1)),lower(?5))",
        [root, path, &prefix, sep, q],
    )?;
    let mut tree = std::collections::BTreeMap::new();
    for mut row in docs.into_iter().chain(names) {
        let file = if row["item_id"].is_number() {
            PathBuf::from(field(&row, "directory")).join(field(&row, "title"))
        } else {
            PathBuf::from(field(&row, "path"))
        };
        let Ok(relative) = file.strip_prefix(path) else {
            continue;
        };
        let mut node = PathBuf::from(path);
        for (depth, name) in relative.iter().enumerate() {
            node.push(name);
            if node == file {
                row["path"] = json!(file);
                row["depth"] = json!(depth);
                row["title"] = json!(name.to_string_lossy());
                tree.entry(node.clone()).or_insert(row);
                break;
            }
            tree.entry(node.clone()).or_insert_with(|| {
                json!({
                    "id":format!("dir:{}",node.display()),"title":name.to_string_lossy(),
                    "path":node,"kind":"directory","depth":depth
                })
            });
        }
    }
    Ok(tree.into_values().collect())
}

pub fn children(
    db: &Connection,
    mode: usize,
    root: &str,
    path: &str,
    query: &str,
) -> Result<Vec<Value>> {
    let q = query.trim();
    if root.is_empty() {
        return Ok(vec![]);
    }
    let mut values = if mode == 0 {
        if !q.is_empty() {
            return branches_matching(db, root, path, q);
        }
        directory(db, root, path)?
    } else {
        let filter=match mode{
            1=>"r.id=?1 OR r.id IN (SELECT record_id FROM captures WHERE source_id=?1
                  UNION SELECT to_id FROM links WHERE from_id=?1 AND confirmed=1
                  UNION SELECT from_id FROM links WHERE to_id=?1 AND confirmed=1
                  UNION SELECT l.file_id FROM locations l JOIN roots d ON d.id=l.root_id WHERE d.record_id=?1)",
            2=>"r.id IN (SELECT record_id FROM events WHERE substr(date_value,1,4)=?1)",
            _=>"r.kind=?1",
        };
        rows(
            db,
            &format!(
                "SELECT r.id,r.title,r.kind,r.summary,r.status FROM records r
            WHERE {filter} ORDER BY r.kind='file',r.title COLLATE NOCASE,r.id"
            ),
            [root],
        )?
    };
    if !q.is_empty() {
        let key = q.to_lowercase();
        values.retain(|v| {
            ["title", "path", "summary"]
                .iter()
                .any(|k| field(v, k).to_lowercase().contains(&key))
        });
    }
    Ok(values)
}

pub fn inspect(db: &Connection, item: &Value) -> Result<Value> {
    let mut value = item.clone();
    let id = field(item, "id");
    if id.is_empty() || item["kind"] == "directory" {
        return Ok(value);
    }
    if let Some(item_id) = item["item_id"].as_i64() {
        value["reason"] = json!("仅文件名");
        value["links"] = rows(
            db,
            "SELECT r.id,r.title FROM records r JOIN inventory_refs a ON r.id=a.record_id
            JOIN inventory_directories d ON d.source_id=a.source_id AND a.directory=d.path
            JOIN inventory_items i ON i.directory_id=d.id AND i.title=a.title
            WHERE i.id=? AND i.size=a.size AND i.modified_ns=a.modified_ns",
            [item_id],
        )?
        .into();
        return Ok(value);
    }
    if item["kind"] != "file" {
        return catalog::get_record(db, id);
    }
    let file = field(item, "file_id");
    let file = if file.is_empty() { id } else { file };
    let mut meta = rows(
        db,
        "SELECT f.id AS file_id,f.media_type,f.extraction_state,f.content_hash,
               substr(f.body,1,2000) AS snippet,x.method,x.pages
               FROM files f LEFT JOIN extractions x ON x.file_id=f.id WHERE f.id=?",
        [file],
    )?
    .pop()
    .context("文件索引已变化")?;
    for (key, v) in meta.as_object_mut().unwrap() {
        value[key.as_str()] = v.take();
    }
    let locations=rows(db,"SELECT file_id,path,state,last_seen FROM locations WHERE file_id=? ORDER BY state='available' DESC,path",[file])?;
    if field(item, "path").is_empty() && !locations.is_empty() {
        value["path"] = locations[0]["path"].clone();
        value["state"] = locations[0]["state"].clone();
        value["last_seen"] = locations[0]["last_seen"].clone();
    }
    if let Some(at) = locations.iter().find(|p| p["path"] == value["path"]) {
        value["last_seen"] = at["last_seen"].clone();
        value["state"] = at["state"].clone();
    }
    value["originals"] = json!(locations
        .iter()
        .filter(|p| p["state"] == "available")
        .count());
    value["files"] = locations.into();
    value["links"] = rows(
        db,
        "SELECT r.id,r.title FROM record_files a JOIN records r ON a.record_id=r.id
        WHERE a.file_id=? AND r.kind!='file' ORDER BY r.title",
        [file],
    )?
    .into();
    value["versions"] = rows(
        db,
        "SELECT f.id,f.content_hash,l.state FROM locations l JOIN files f ON f.id=l.file_id
        WHERE l.path=?1 AND f.id!=?2 ORDER BY l.last_seen DESC",
        [field(&value, "path"), file],
    )?
    .into();
    Ok(value)
}

pub fn link_file(db: &Connection, target: &str, src: &Value) -> Result<()> {
    require_local(db)?;
    let tx = db.unchecked_transaction()?;
    ensure!(
        tx.prepare("SELECT 1 FROM records WHERE id=? AND kind!='file'")?
            .exists([target])?,
        "需要已有档案"
    );
    if let Some(item) = src["item_id"].as_i64() {
        let p = files::inventory::located_file(&tx, item)?;
        ensure!(p == Path::new(field(src, "path")), "位置已变更");
        files::inventory::link(&tx, target, item)?;
    } else {
        let fid = field(src, "file_id");
        files::verify_source(&tx, fid, field(src, "path"))?;
        catalog::edit(&tx, "attach", &json!({"record_id":target,"file_id":fid}))?;
    }
    ws::activity(&tx, "LINK", target, field(src, "title"), field(src, "path"))?;
    tx.commit()?;
    Ok(())
}
