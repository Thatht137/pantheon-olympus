use super::*;
use serde::{Deserialize, Serialize};
use std::io;

// 预览、确认和恢复均使用同一份清单。
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Plan {
    kind: String,
    undo_of: Option<String>,
    source: PathBuf,
    target: PathBuf,
    source_root: String,
    target_root: String,
    file_id: String,
    content_hash: String,
    fingerprint: String,
    mtime_ns: i64,
    size: u64,
    count: usize,
    conflict: bool,
}

struct Guard {
    path: PathBuf,
    root_id: String,
    dirs: Vec<File>,
}

impl Guard {
    fn parent(&self) -> &File {
        self.dirs.last().expect("已校验父目录")
    }
}

fn guard(db: &Connection, path: &Path) -> Result<Guard> {
    writable(db)?;
    validate_components(path)?;
    let abs = std::path::absolute(path)?;
    let name = abs.file_name().context("请输入具体文件名")?;
    let dir = trusted_directory(abs.parent().context("文件路径缺少父目录")?)?;
    let path = dir.join(name);
    let mut stmt = db.prepare("SELECT id,path FROM roots ORDER BY length(path) DESC")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let root = PathBuf::from(row.get::<_, String>(1)?);
        if !in_scope(&dir, &root) {
            continue;
        }
        ensure!(validate_root(db, &root)? == root, "根目录已变更");
        let mut sub = db.prepare("SELECT path FROM root_boundaries WHERE parent=?")?;
        for item in sub.query_map([row.get::<_, String>(0)?], |r| r.get::<_, String>(0))? {
            ensure!(!in_scope(&dir, Path::new(&item?)), "子目录未授权");
        }
        let rel = path.strip_prefix(&root).context("路径越界")?;
        ensure!(
            !rel.components().any(|c| excluded(c.as_os_str())),
            "路径位于排除范围"
        );
        ensure!(
            !private_area(db)?.is_some_and(|p| in_scope(&path, &p)),
            "禁止在工作区内部操作"
        );
        let dirs = dir
            .ancestors()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(platform::guard_directory)
            .collect::<Result<Vec<_>>>()?;
        return Ok(Guard {
            path,
            root_id: row.get(0)?,
            dirs,
        });
    }
    bail!("路径越界，请在已授权根目录内选择")
}

fn occupied(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn verify_content(file: &mut File, hash: &str, stamp: &str, mtime: i64, size: u64) -> Result<()> {
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && !platform::is_link(&meta),
        "只能移动普通文件"
    );
    ensure!(
        meta.len() == size && modified(&meta)? == mtime && platform::fingerprint(file)? == stamp,
        "文件已被替换或修改，请重新扫描"
    );
    let (actual, _) = scanner::digest(file, false, &AtomicBool::new(false))?;
    ensure!(
        actual == hash && modified(&file.metadata()?)? == mtime,
        "内容已变更，请重新扫描"
    );
    Ok(())
}

fn prepare(
    db: &Connection,
    source: &Guard,
    target: &Guard,
    undo_of: Option<String>,
) -> Result<Plan> {
    let (file_id, hash, stamp, mtime, size): (String, String, String, i64, u64) = db
        .query_row(
            "SELECT l.file_id,f.content_hash,l.fingerprint,l.mtime_ns,f.size FROM locations l
         JOIN files f ON f.id=l.file_id WHERE l.root_id=?1 AND l.path=?2 AND l.state='available'",
            params![source.root_id, text(&source.path)?],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?
        .context("源文件未索引或路径离线，请先扫描")?;
    let mut file = checked_file(&source.path)?;
    ensure!(
        platform::same_volume(&file, target.parent())?,
        "当前版本只支持同卷移动，跨卷操作已拒绝"
    );
    verify_content(&mut file, &hash, &stamp, mtime, size)?;
    let conflict=occupied(&target.path)? || db.query_row(
        "SELECT EXISTS(SELECT 1 FROM locations WHERE path=?1 AND file_id!=?2 AND state!='changed')",
        params![text(&target.path)?,file_id], |r|r.get::<_,bool>(0))?;
    Ok(Plan {
        kind: if undo_of.is_some() { "undo" } else { "move" }.into(),
        undo_of,
        source: source.path.clone(),
        target: target.path.clone(),
        source_root: source.root_id.clone(),
        target_root: target.root_id.clone(),
        file_id,
        content_hash: hash,
        fingerprint: stamp,
        mtime_ns: mtime,
        size,
        count: 1,
        conflict,
    })
}

pub fn preview_move(db: &Connection, source: &Path, target: &Path) -> Result<Value> {
    let src = guard(db, source)?;
    let dst = guard(db, target)?;
    Ok(serde_json::to_value(prepare(db, &src, &dst, None)?)?)
}

pub fn preview_undo(db: &Connection, id: &str) -> Result<Value> {
    let payload: String = db
        .query_row(
            "SELECT payload FROM operations WHERE id=?1 AND kind='move' AND state='done'",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .context("没有可撤销的移动记录")?;
    let done: Plan = serde_json::from_str(&payload)?;
    let src = guard(db, &done.target)?;
    let dst = guard(db, &done.source)?;
    let plan = prepare(db, &src, &dst, Some(id.to_string()))?;
    ensure!(
        plan.file_id == done.file_id
            && plan.fingerprint == done.fingerprint
            && plan.mtime_ns == done.mtime_ns
            && plan.content_hash == done.content_hash
            && plan.target_root == done.source_root
            && plan.source_root == done.target_root,
        "原件或授权范围已变化，无法撤销"
    );
    Ok(serde_json::to_value(plan)?)
}

fn finish(db: &Connection, id: &str, plan: &Plan) -> Result<()> {
    let from = text(&plan.source)?;
    let to = text(&plan.target)?;
    db.execute(
        "DELETE FROM locations WHERE file_id=?1 AND path=?2",
        params![plan.file_id, from],
    )?;
    db.execute("INSERT INTO locations(file_id,root_id,path,mtime_ns,fingerprint,scan_token)
        VALUES(?1,?2,?3,?4,?5,(SELECT scan_token FROM roots WHERE id=?2))
        ON CONFLICT(file_id,path) DO UPDATE SET root_id=excluded.root_id, last_seen=CURRENT_TIMESTAMP,
        state='available',mtime_ns=excluded.mtime_ns,fingerprint=excluded.fingerprint,scan_token=excluded.scan_token",
        params![plan.file_id,plan.target_root,to,plan.mtime_ns,plan.fingerprint])?;
    if plan.source_root == plan.target_root {
        // 仅同步本机同一授权目录内的路径，活动历史保留原样。
        let device = crate::workspace::device();
        db.execute("UPDATE OR REPLACE project_favorites SET path=?1 WHERE path=?2 AND root_id=?3 AND device=?4",
            params![to,from,plan.source_root,device])?;
        db.execute("UPDATE OR REPLACE reading_positions SET path=?1 WHERE path=?2 AND file_id=?3 AND device=?4",
            params![to,from,plan.file_id,device])?;
        db.execute(
            "UPDATE work_context SET anchor=?1 WHERE anchor=?2 AND route='project' AND device=?3",
            params![to, from, device],
        )?;
    }
    db.execute("UPDATE operations SET state='done' WHERE id=?1", [id])?;
    if let Some(prior) = &plan.undo_of {
        ensure!(
            db.execute(
                "UPDATE operations SET state='undone' WHERE id=?1 AND state='done'",
                [prior]
            )? == 1,
            "原操作状态已变化"
        );
    }
    Ok(())
}

pub fn execute(db: &Connection, plan: &Value) -> Result<Value> {
    writable(db)?;
    let approved: Plan = serde_json::from_value(plan.clone())?;
    ensure!(!approved.conflict, "目标已存在或已被占用，禁止覆盖");
    let src = guard(db, &approved.source)?;
    let dst = guard(db, &approved.target)?;
    let id = Uuid::new_v4().to_string();
    let tx = immediate(db)?;
    let current = if let Some(prior) = &approved.undo_of {
        preview_undo(db, prior)?
    } else {
        serde_json::to_value(prepare(db, &src, &dst, None)?)?
    };
    ensure!(&current == plan, "操作清单已变化，请重新预览");
    ensure!(
        !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM operations WHERE state='pending')",
            [],
            |r| r.get::<_, bool>(0)
        )?,
        "存在待恢复操作，请先恢复"
    );
    tx.execute(
        "INSERT INTO operations(id,kind,state,payload) VALUES(?1,?2,'pending',?3)",
        params![id, approved.kind, serde_json::to_string(&approved)?],
    )?;
    tx.commit()?;

    let tx = immediate(db)?;
    ensure!(
        tx.query_row("SELECT state FROM operations WHERE id=?1", [&id], |r| {
            r.get::<_, String>(0)
        })? == "pending",
        "操作已取消，请重新预览"
    );
    let moved = (|| -> Result<()> {
        ensure!(!occupied(&dst.path)?, "目标已存在，禁止覆盖");
        let mut file = platform::open_for_move(&src.path)?;
        verify_content(
            &mut file,
            &approved.content_hash,
            &approved.fingerprint,
            approved.mtime_ns,
            approved.size,
        )?;
        platform::rename(&file, src.parent(), dst.parent(), &src.path, &dst.path)
    })();
    if let Err(err) = moved {
        tx.execute("UPDATE operations SET state='failed' WHERE id=?1", [&id])?;
        tx.commit()?;
        return Err(err);
    }
    finish(db, &id, &approved)?;
    tx.commit()?;
    Ok(json!({"id":id,"kind":approved.kind,"source":approved.source,"target":approved.target}))
}

fn reconcile(db: &Connection, id: &str, plan: &Plan) -> Result<()> {
    let src = guard(db, &plan.source)?;
    let dst = guard(db, &plan.target)?;
    ensure!(
        src.root_id == plan.source_root && dst.root_id == plan.target_root,
        "授权范围已变化"
    );
    let before = occupied(&src.path)?;
    let after = occupied(&dst.path)?;
    ensure!(before != after, "无法确定移动结果，保留待恢复状态");
    let mut file = checked_file(if after { &dst.path } else { &src.path })?;
    verify_content(
        &mut file,
        &plan.content_hash,
        &plan.fingerprint,
        plan.mtime_ns,
        plan.size,
    )?;
    if after {
        finish(db, id, plan)?;
    } else {
        db.execute("UPDATE operations SET state='cancelled' WHERE id=?1", [id])?;
    }
    Ok(())
}

pub fn recover(db: &Connection) -> Result<Value> {
    writable(db)?;
    let tx = immediate(db)?;
    let pending = tx
        .prepare("SELECT id,payload FROM operations WHERE state='pending'")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut unresolved = 0;
    for (id, payload) in &pending {
        let plan = serde_json::from_str(payload)?;
        if let Err(e) = reconcile(db, id, &plan) {
            if e.is::<rusqlite::Error>() {
                return Err(e);
            }
            unresolved += 1;
        }
    }
    tx.commit()?;
    Ok(json!({"recovered":pending.len()-unresolved,"unresolved":unresolved}))
}
