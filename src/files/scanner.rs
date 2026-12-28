use super::*;
use std::io::{self, Read};

pub(super) const CONTENT_LIMIT: u64 = 1024 * 1024;

#[derive(Default)]
struct Totals {
    files: usize,
    bytes: u64,
    excluded: usize,
    errors: usize,
}

struct Walker<'a> {
    cancel: &'a AtomicBool,
    private: Option<PathBuf>,
    stats: Totals,
    boundaries: Vec<PathBuf>,
}

impl Walker<'_> {
    fn walk(&mut self, dir: &Path, visit: &mut impl FnMut(&Path) -> Result<()>) -> Result<()> {
        let Ok(_guard) = platform::guard_directory(dir) else {
            self.stats.errors += 1;
            return Ok(());
        };
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(_) => {
                self.stats.errors += 1;
                return Ok(());
            }
        };
        for result in entries {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(entry) = result else {
                self.stats.errors += 1;
                continue;
            };
            let path = entry.path();
            if excluded(&entry.file_name())
                || self.private.as_ref().is_some_and(|p| in_scope(&path, p))
            {
                self.stats.excluded += 1;
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                self.stats.errors += 1;
                continue;
            };
            if inventory::unavailable(&meta) {
                self.stats.excluded += 1;
            } else if meta.is_dir() {
                if self.boundaries.iter().any(|p| in_scope(&path, p))
                    || entry.file_name().to_string_lossy().starts_with('.')
                    || path.join(".olympusignore").try_exists().unwrap_or(true)
                {
                    self.stats.excluded += 1;
                } else {
                    self.walk(&path, visit)?;
                }
            } else if meta.is_file() && inventory::file_excluded(&entry.file_name()) {
                self.stats.excluded += 1;
            } else if meta.is_file() {
                self.stats.files += 1;
                self.stats.bytes = self.stats.bytes.saturating_add(meta.len());
                visit(&path)?;
            }
        }
        Ok(())
    }
}

pub(super) fn boundaries(db: &Connection, dir: &Path) -> Result<Vec<PathBuf>> {
    let mut stmt=db.prepare("SELECT path FROM roots UNION SELECT b.path FROM root_boundaries b JOIN roots r ON b.parent=r.id WHERE r.path=?")?;
    let rows = stmt.query_map([text(dir)?], |r| r.get::<_, String>(0))?;
    let mut excluded = Vec::new();
    for path in rows {
        let path = PathBuf::from(path?);
        if in_scope(&path, dir) && !in_scope(dir, &path) {
            excluded.push(path);
        }
    }
    Ok(excluded)
}

pub fn preview_root(db: &Connection, path: &Path) -> Result<Value> {
    preview_root_cancel(db, path, &AtomicBool::new(false))
}

pub fn preview_root_cancel(db: &Connection, path: &Path, cancel: &AtomicBool) -> Result<Value> {
    let root = validate_root(db, path)?;
    let mut walker = Walker {
        boundaries: boundaries(db, &root)?,
        cancel,
        private: private_area(db)?,
        stats: Totals::default(),
    };
    walker.walk(&root, &mut |_| Ok(()))?;
    let stats = walker.stats;
    let projects=crate::catalog::rows(db,"SELECT p.path,r.title FROM project_paths p JOIN records r ON p.record_id=r.id ORDER BY p.path",[])?;
    let mut related = vec![];
    for p in projects {
        let path = Path::new(p["path"].as_str().unwrap_or(""));
        let parent = in_scope(&root, path);
        let child = in_scope(path, &root);
        if parent || child {
            let relation = match (parent, child) {
                (true, true) => "same",
                (true, _) => "parent",
                _ => "child",
            };
            related.push(json!({"title":p["title"],"path":p["path"],"relation":relation}));
        }
    }
    Ok(
        json!({"path":root, "projects":related,"name":root.file_name().and_then(|s|s.to_str()), "files":stats.files,"bytes":stats.bytes,
        "excluded":stats.excluded,"errors":stats.errors,"cancelled":cancel.load(Ordering::Relaxed)}),
    )
}

pub fn add_root(db: &Connection, path: &Path, record_id: Option<&str>) -> Result<Value> {
    let root = validate_root(db, path)?;
    let inner = db.is_autocommit().then(|| immediate(db)).transpose()?;
    let tx = db;
    let existing = tx
        .prepare("SELECT id,path,record_id FROM roots")?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut nested = vec![];
    for (id, stored, linked) in existing {
        let path = Path::new(&stored);
        if in_scope(&root, path) && in_scope(path, &root) {
            if let Some(record_id) = record_id {
                ensure!(
                    linked.as_deref().is_none_or(|s| s == record_id),
                    "该根目录已登记到其他项目"
                );
                tx.execute(
                    "UPDATE roots SET record_id=?1 WHERE id=?2",
                    params![record_id, id],
                )?;
            }
            if let Some(transaction) = inner {
                transaction.commit()?;
            }
            return Ok(json!({"id":id,"path":stored}));
        }
        if in_scope(&root, path) || in_scope(path, &root) {
            ensure!(
                record_id.is_some() && linked.is_some(),
                "目录与已登记的根重叠，请按项目登记"
            );
            nested.push((id, stored));
        }
    }
    let id = Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO roots(id,path,record_id) VALUES(?1,?2,?3)",
        params![id, text(&root)?, record_id],
    )?;
    for (old, stored) in nested {
        let child = in_scope(&root, Path::new(&stored));
        let (parent, boundary) = if child {
            (old.as_str(), text(&root)?)
        } else {
            (id.as_str(), stored.as_str())
        };
        tx.execute(
            "INSERT OR IGNORE INTO root_boundaries(parent,path) VALUES(?,?)",
            [parent, boundary],
        )?;
        if child {
            let prefix = format!("{}{}", boundary, std::path::MAIN_SEPARATOR);
            tx.execute(
                "UPDATE roots SET scan_token='' WHERE id=? AND state='scanning'",
                [parent],
            )?;
            tx.execute("UPDATE locations SET root_id=?1,scan_token='' WHERE root_id=?2 AND substr(path,1,length(?3))=?3",
                params![id,parent,prefix])?;
        }
    }
    if let Some(transaction) = inner {
        transaction.commit()?;
    }
    Ok(json!({"id":id,"path":root}))
}

pub fn remove_root(db: &Connection, root_id: &str) -> Result<Value> {
    writable(db)?;
    let tx = immediate(db)?;
    ensure!(!tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM operations WHERE state='pending'
         AND (json_extract(payload,'$.source_root')=?1 OR json_extract(payload,'$.target_root')=?1))",
        [root_id], |row| row.get::<_,bool>(0))?, "有待恢复的操作，请先恢复");
    let orphaned = tx
        .prepare(
            "SELECT DISTINCT l.file_id FROM locations l WHERE l.root_id=?1
         AND NOT EXISTS(SELECT 1 FROM locations o WHERE o.file_id=l.file_id AND o.root_id!=?1)",
        )?
        .query_map([root_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    tx.execute("DELETE FROM task_trust WHERE task IN (SELECT t.id FROM task_definitions t JOIN roots r ON t.project=r.record_id WHERE r.id=?)",[root_id])?;
    tx.execute("DELETE FROM project_devices WHERE (project,path) IN (SELECT record_id,path FROM roots WHERE id=?)",[root_id])?;
    tx.execute("DELETE FROM project_paths WHERE (record_id,path) IN (SELECT record_id,path FROM roots WHERE id=?1)", [root_id])?;
    ensure!(
        tx.execute("DELETE FROM roots WHERE id=?1", [root_id])? == 1,
        "未找到索引根"
    );
    for id in &orphaned {
        tx.prepare_cached(
            "UPDATE evidence SET file_id=NULL,review_state='stale' WHERE file_id=?1",
        )?
        .execute([id])?;
        tx.prepare_cached("DELETE FROM files WHERE id=?1")?
            .execute([id])?;
        tx.prepare_cached("DELETE FROM records WHERE kind='file' AND id=?1")?
            .execute([id])?;
    }
    tx.execute(
        "UPDATE operations SET state='detached',payload='{}'
        WHERE json_extract(payload,'$.source_root')=?1 OR json_extract(payload,'$.target_root')=?1",
        [root_id],
    )?;
    tx.commit()?;
    Ok(
        json!({"id":root_id,"removed":orphaned.len(),"originals_untouched":true,"backups_retained":true}),
    )
}

pub(super) fn media_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "txt" | "md" | "rst" | "log" | "csv" | "tsv" | "org" | "tex" => "text/plain",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

pub(super) fn digest(
    file: &mut File,
    keep: bool,
    cancel: &AtomicBool,
) -> Result<(String, Vec<u8>)> {
    let mut sha = Sha256::new();
    let mut body = Vec::new();
    let mut buffer = vec![0u8; 64 * 1024];
    while !cancel.load(Ordering::Relaxed) {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok((format!("{:x}", sha.finalize()), body));
        }
        sha.update(&buffer[..n]);
        let limit = if keep { CONTENT_LIMIT as usize } else { 8192 };
        let retain = n.min(limit.saturating_sub(body.len()));
        body.extend_from_slice(&buffer[..retain]);
    }
    Err(io::Error::from(io::ErrorKind::Interrupted).into())
}

pub(crate) fn sensitive(body: &[u8]) -> bool {
    let prefix = String::from_utf8_lossy(body).to_ascii_lowercase();
    (prefix.contains("-----begin") && prefix.contains("private key-----"))
        || [
            "aws_secret_access_key",
            "api_key=",
            "api-key:",
            "access_token=",
            "password=",
            "authorization: bearer ",
        ]
        .iter()
        .any(|marker| prefix.contains(marker))
}

enum Update {
    Indexed,
    Unchanged,
    Excluded,
}

fn index_one(
    db: &Connection,
    path: &Path,
    root_id: &str,
    token: &str,
    manual: bool,
    cancel: &AtomicBool,
) -> Result<Update> {
    let name = text(path)?;
    let mut file = checked_file(path)?;
    let meta = file.metadata()?;
    let mtime = modified(&meta)?;
    let fingerprint = platform::fingerprint(&file)?;
    let unchanged = db
        .prepare_cached(
            "UPDATE locations SET state='available',last_seen=CURRENT_TIMESTAMP,scan_token=?1
         WHERE path=?2 AND root_id=?3 AND state!='changed' AND mtime_ns=?4 AND fingerprint=?5
         AND EXISTS(SELECT 1 FROM files WHERE id=locations.file_id AND size=?6
              AND NOT (?7 AND media_type='text/plain' AND extraction_state='unindexed' AND size<=?8))",
        )?
        .execute(params![
            token,
            name,
            root_id,
            mtime,
            fingerprint,
            meta.len(),manual, CONTENT_LIMIT
        ])?;
    if unchanged != 0 {
        return Ok(Update::Unchanged);
    }

    let media = media_type(path);
    let keep = meta.len() <= CONTENT_LIMIT;
    let (hash, bytes) = digest(&mut file, keep, cancel)?;
    let after = file.metadata()?;
    if after.len() != meta.len() || modified(&after)? != mtime {
        return Err(io::Error::other("扫描时文件已变更").into());
    }
    if sensitive(&bytes) {
        return Ok(Update::Excluded);
    }
    let (state, body) = if media == "text/plain" && keep {
        match String::from_utf8(bytes) {
            Ok(s) if !s.contains('\0') => ("indexed", s),
            _ => ("failed", String::new()),
        }
    } else {
        ("unindexed", String::new())
    };
    let candidate = Uuid::new_v4().to_string();
    let file_id: String = db.prepare_cached(
        "INSERT INTO files(id,content_hash,size,media_type,extraction_state,body)
         VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(content_hash) DO UPDATE SET
           media_type=CASE WHEN excluded.extraction_state='indexed' THEN excluded.media_type ELSE media_type END,
           body=CASE WHEN excluded.extraction_state='indexed' THEN excluded.body ELSE body END,
           extraction_state=CASE WHEN excluded.extraction_state='indexed' THEN 'indexed' ELSE extraction_state END
         RETURNING id")?
        .query_row(params![candidate,hash,meta.len(),media,state,body],|r| r.get(0))?;
    if file_id == candidate {
        let title = path
            .file_name()
            .and_then(OsStr::to_str)
            .context("文件名无效")?;
        db.prepare_cached("INSERT INTO records(id,kind,title) VALUES(?1,'file',?2)")?
            .execute(params![file_id, title])?;
        db.prepare_cached("INSERT INTO record_files(record_id,file_id) VALUES(?1,?1)")?
            .execute([&file_id])?;
    }
    db.prepare_cached(
        "UPDATE locations SET state='changed' WHERE path=?1 AND file_id!=?2 AND state!='changed'",
    )?
    .execute(params![name, file_id])?;
    db.prepare_cached(
        "INSERT INTO locations(file_id,root_id,path,mtime_ns,fingerprint,scan_token)
         VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(file_id,path) DO UPDATE SET
         root_id=excluded.root_id,state='available',last_seen=CURRENT_TIMESTAMP,
         mtime_ns=excluded.mtime_ns,fingerprint=excluded.fingerprint,scan_token=excluded.scan_token")?
        .execute(params![file_id,root_id,name,mtime,fingerprint,token])?;
    if state == "indexed" {
        crate::materials::observe(db, &file_id, path, &body)?;
        crate::memory::observe(db, &file_id, path, &body)?;
    }
    Ok(Update::Indexed)
}

pub fn scan(db: &Connection, cancel: &AtomicBool, progress: impl Fn(usize)) -> Result<Value> {
    scan_observed(db, cancel, progress, None)
}

pub(crate) fn scan_observed(
    db: &Connection,
    cancel: &AtomicBool,
    progress: impl Fn(usize),
    only: Option<&str>,
) -> Result<Value> {
    writable(db)?;
    let roots = db
        .prepare("SELECT id,path FROM roots WHERE ?1 IS NULL OR (id=?1 AND id IN (SELECT root_id FROM review_sources)) ORDER BY path")?
        .query_map([only], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let (mut processed, mut indexed, mut unchanged, mut errors, mut excluded_count) =
        (0usize, 0, 0, 0, 0);
    let (mut offline, mut denied) = (0, 0);
    for (id, path) in roots {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let token = Uuid::new_v4().to_string();
        let root = match validate_root(db, Path::new(&path)).and_then(|p| {
            fs::read_dir(&p)?;
            Ok(p)
        }) {
            Ok(p) => p,
            Err(e) => {
                let state = if e
                    .downcast_ref::<io::Error>()
                    .is_some_and(|e| e.kind() == io::ErrorKind::PermissionDenied)
                {
                    denied += 1;
                    "denied"
                } else {
                    offline += 1;
                    "offline"
                };
                let tx = immediate(db)?;
                tx.execute(
                    "UPDATE roots SET state=?1,scan_token=?2 WHERE id=?3",
                    params![state, token, id],
                )?;
                tx.execute(
                    "UPDATE locations SET state=?1 WHERE root_id=?2 AND state!='changed'",
                    params![state, id],
                )?;
                tx.commit()?;
                errors += 1;
                continue;
            }
        };
        if db.execute(
            "UPDATE roots SET state='scanning',scan_token=?1 WHERE id=?2 AND
             (?3 IS NULL OR id IN (SELECT root_id FROM review_sources))",
            params![token, id, only],
        )? == 0
        {
            continue;
        }
        let mut walker = Walker {
            boundaries: boundaries(db, &root)?,
            cancel,
            private: private_area(db)?,
            stats: Totals::default(),
        };
        let mut batch: Option<Transaction<'_>> = None;
        let mut failures = 0;
        walker.walk(&root, &mut |path| {
            if batch.is_none() {
                let tx = immediate(db)?;
                ensure!(
                    tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM roots WHERE id=?1 AND scan_token=?2)",
                        params![id, token],
                        |r| r.get::<_, bool>(0)
                    )?,
                    "索引根已变更，请重试"
                );
                batch = Some(tx);
            }
            match index_one(db, path, &id, &token, only.is_none(), cancel) {
                Ok(Update::Indexed) => indexed += 1,
                Ok(Update::Unchanged) => unchanged += 1,
                Ok(Update::Excluded) => excluded_count += 1,
                Err(e) if e.is::<io::Error>() => {
                    if cancel.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    failures += 1;
                }
                Err(e) => return Err(e),
            }
            processed += 1;
            if processed % 128 == 0 {
                if let Some(tx) = batch.take() {
                    tx.commit()?;
                }
            }
            progress(processed);
            Ok(())
        })?;
        if let Some(tx) = batch {
            tx.commit()?;
        }
        failures += walker.stats.errors;
        errors += failures;
        excluded_count += walker.stats.excluded;
        let cancelled = cancel.load(Ordering::Relaxed);
        let state = if cancelled {
            "cancelled"
        } else if failures > 0 {
            "partial"
        } else {
            "ready"
        };
        let tx = immediate(db)?;
        ensure!(tx.execute("UPDATE roots SET state=?1,last_scan=CURRENT_TIMESTAMP WHERE id=?2 AND scan_token=?3",
            params![state,id,token])? == 1, "索引根已变更，请重试");
        if !cancelled && failures == 0 {
            crate::materials::bind_sources(&tx, &id)?;
            tx.execute("UPDATE locations SET state=?1 WHERE root_id=?2 AND scan_token!=?3 AND state!='changed'",
                params!["missing",id,token])?;
        }
        tx.execute("UPDATE evidence SET review_state='stale' WHERE file_id IN
            (SELECT file_id FROM locations WHERE root_id=?1 AND state='changed')
            AND NOT EXISTS(SELECT 1 FROM locations WHERE file_id=evidence.file_id AND state='available')", [&id])?;
        tx.commit()?;
    }
    Ok(
        json!({"processed":processed,"indexed":indexed,"unchanged":unchanged,"excluded":excluded_count,
        "errors":errors,"offline":offline,"denied":denied,"cancelled":cancel.load(Ordering::Relaxed)}),
    )
}
