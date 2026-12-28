use super::*;
use rusqlite::{types::ValueRef, Transaction, TransactionBehavior};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub path: PathBuf,
    pub from: usize,
    pub to: usize,
    pub backup: PathBuf,
    pub needed: u64,
    pub free: u64,
    #[serde(skip)]
    identity: String,
}

#[cfg(windows)]
fn free_space(path: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path = path
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let mut bytes = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(bytes)
}
#[cfg(target_os = "linux")]
fn free_space(path: &Path) -> Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut data = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(path.as_ptr(), data.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let data = unsafe { data.assume_init() };
    Ok(data.f_frsize.saturating_mul(data.f_bavail))
}

pub fn read(path: &Path) -> Result<Connection> {
    safe_path(path)?;
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_millis(350))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")?;
    check(&db)?;
    let mode: String = db.query_row("SELECT value FROM settings WHERE key='mode'", [], |r| {
        r.get(0)
    })?;
    ensure!(mode == "local", "工作区类型不匹配");
    Ok(db)
}
fn version(db: &Connection) -> Result<usize> {
    let v: usize = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    ensure!((1..=MIGRATIONS.len()).contains(&v), "不支持此工作区版本");
    Ok(v)
}
fn schema(db: &Connection, v: usize) -> Result<()> {
    let n: usize = db.query_row(
        "SELECT count(*) FROM schema_migrations WHERE version BETWEEN 1 AND ?",
        [v],
        |r| r.get(0),
    )?;
    ensure!(n == v, "迁移记录不完整");
    Ok(())
}
fn identity(path: &Path) -> Result<String> {
    let file = fs::File::open(path)?;
    crate::files::platform::fingerprint(&file)
}
fn size(db: &Connection) -> Result<u64> {
    let pages: u64 = db.query_row("PRAGMA page_count", [], |r| r.get(0))?;
    let bytes: u64 = db.query_row("PRAGMA page_size", [], |r| r.get(0))?;
    Ok((pages * bytes)
        .saturating_mul(2)
        .saturating_add(32 * 1024 * 1024))
}
pub fn plan(name: &str) -> Result<Option<Plan>> {
    inspect(location(name)?)
}
fn inspect(path: PathBuf) -> Result<Option<Plan>> {
    let db = read(&path)?;
    let from = version(&db)?;
    if from == MIGRATIONS.len() {
        return Ok(None);
    }
    let dir = path.parent().context("工作区路径无效")?;
    let backup = dir
        .join("backups")
        .join(format!("before-v{from}-{}.sqlite", uuid::Uuid::new_v4()));
    Ok(Some(Plan {
        identity: identity(&path)?,
        needed: size(&db)?,
        free: free_space(dir)?,
        path,
        backup,
        from,
        to: MIGRATIONS.len(),
    }))
}

fn digest(db: &Connection, from: usize) -> Result<Vec<(String, u64, Vec<u8>)>> {
    let mut results = vec![];
    let groups = [
        "records aliases tags evidence events links project_paths",
        "roots locations record_files operations files",
        "extractions",
        "inventory_sources inventory_directories inventory_items",
        "highlights inventory_refs",
        "inventory_recent suggestions suggestion_items",
        "project_state work_context activities captures keywords",
        "material_groups material_fields material_files material_changes showcase",
        "questions review_sources revisit_clues attempts attempt_drafts link_notes",
        "project_devices task_definitions task_runs root_boundaries",
        "activity_reads project_inventory git_snapshot",
        "project_favorites reading_positions",
    ];
    for table in groups
        .iter()
        .take(from)
        .flat_map(|s| s.split_ascii_whitespace())
    {
        let cols = match table {
            "records" if from < 3 => {
                "id,kind,title,summary,status,created_at,updated_at,number,version,prefix"
            }
            "inventory_sources" if from < 6 => {
                "id,path,kind,files,bytes,excluded,errors,updated_at"
            }
            _ => "*",
        };
        let mut query = db.prepare(&format!("SELECT {cols} FROM {table} ORDER BY rowid"))?;
        let width = query.column_count();
        let mut rows = query.query([])?;
        let mut count = 0;
        let mut hash = Sha256::new();
        while let Some(row) = rows.next()? {
            count += 1;
            for i in 0..width {
                match row.get_ref(i)? {
                    ValueRef::Null => hash.update([0]),
                    ValueRef::Integer(n) => {
                        hash.update([1]);
                        hash.update(n.to_le_bytes());
                    }
                    ValueRef::Real(x) => {
                        hash.update([2]);
                        hash.update(x.to_le_bytes());
                    }
                    ValueRef::Blob(b) | ValueRef::Text(b) => {
                        hash.update([3]);
                        hash.update(b.len().to_le_bytes());
                        hash.update(b);
                    }
                }
            }
        }
        results.push((table.to_string(), count, hash.finalize().to_vec()));
    }
    Ok(results)
}

pub fn apply(plan: &Plan) -> Result<()> {
    let dir = plan.path.parent().context("工作区路径无效")?;
    safe_path(&plan.path)?;
    safe_path(&plan.backup)?;
    ensure!(
        plan.to == MIGRATIONS.len()
            && plan.from < plan.to
            && plan.backup.parent() == Some(dir.join("backups").as_path()),
        "升级计划已变化"
    );
    ensure!(identity(&plan.path)? == plan.identity, "工作区文件已更换");
    ensure!(!plan.backup.try_exists()?, "备份文件已存在");
    let db = Connection::open_with_flags(
        &plan.path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF;",
    )?;
    db.busy_timeout(Duration::from_millis(450))?;
    let tx = Transaction::new_unchecked(&db, TransactionBehavior::Immediate)
        .context("工作区正在使用，关闭其他写入后重试")?;
    ensure!(
        version(&tx)? == plan.from && identity(&plan.path)? == plan.identity,
        "版本已变，请重新打开"
    );
    schema(&tx, plan.from)?;
    ensure!(
        size(&tx)? <= plan.needed && free_space(dir)? >= plan.needed,
        "空间不足或库已增长，请重新核对"
    );
    // 独立读连接备份。写锁阻止备份后插入新记录。
    let source = read(&plan.path)?;
    snapshot_to(&source, &plan.backup).context("备份校验失败，未升级")?;
    drop(source);
    let backup = read(&plan.backup)?;
    ensure!(version(&backup)? == plan.from, "快照版本不符");
    let saved = digest(&backup, plan.from)?;
    ensure!(saved == digest(&tx, plan.from)?, "备份与原库不一致");
    apply_steps(&tx, plan.from).context("迁移失败，已回滚")?;
    ensure!(saved == digest(&tx, plan.from)?, "升级前后档案或关联不一致");
    tx.execute_batch("DELETE FROM handoffs; DELETE FROM task_trust;")?;
    doctor(&tx)?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy() -> Result<(tempfile::TempDir, Connection, Plan)> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join(FILE);
        let db = Connection::open(&path)?;
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL;
            PRAGMA application_id=0x4f4c5950;PRAGMA user_version=5;
            CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY, applied_at TEXT DEFAULT CURRENT_TIMESTAMP);
            INSERT INTO schema_migrations(version) VALUES(1),(2),(3),(4),(5);")?;
        for sql in MIGRATIONS.iter().take(5) {
            db.execute_batch(sql)?
        }
        db.execute_batch("
            INSERT INTO settings VALUES('mode','local');
            INSERT INTO records(id,kind,title) VALUES('p','project','星河'),('a','award','星河奖');
            INSERT INTO aliases VALUES('a','A25');
            INSERT INTO tags VALUES('a','实验');
            INSERT INTO links VALUES('p','获得','a','manual',1);
            INSERT INTO roots(id,path,record_id) VALUES('r','fixture','p');
            INSERT INTO files(id,content_hash,size,media_type) VALUES('f','abc',5,'text');
            INSERT INTO locations(file_id,path,root_id) VALUES('f','fixture/肖像.txt','r');
            INSERT INTO record_files VALUES('a','f');
            INSERT INTO evidence(id,record_id,field,value,file_id,locator) VALUES('e','a','grade','银','f','第 3 行');
            INSERT INTO events(id,record_id,kind,source_id) VALUES('d','a','award','e');
            INSERT INTO operations(id,kind,state,payload) VALUES('o','move','done','{}');
            INSERT INTO inventory_sources(path) VALUES('fixture');
            INSERT INTO inventory_directories(source_id,path) VALUES(1,'fixture');
            INSERT INTO inventory_items(directory_id,title,size,modified_ns) VALUES(1,'肖像.txt',5,80);
            INSERT INTO inventory_refs(record_id,source_id,directory,title,size,modified_ns) VALUES('a',1,'fixture','肖像.txt',5,80);
            INSERT INTO highlights(position,record_id) VALUES(0,'p');
            INSERT INTO handoffs(token,kind,target,digest,expires) VALUES('pending','record','a','example',unixepoch()+900);")?;
        let plan = inspect(path)?.unwrap();
        Ok((tmp, db, plan))
    }

    #[test]
    fn upgrade_keeps_paths_aliases_and_foreign_keys() -> Result<()> {
        let (_tmp, db, plan) = legacy()?;
        let viewer = read(&plan.path)?;
        assert!(viewer.execute("DELETE FROM records", []).is_err());
        assert_eq!(version(&viewer)?, 5);
        drop(viewer);
        let original = digest(&db, 5)?;
        apply(&plan)?;
        doctor(&db)?;
        assert_eq!(original, digest(&db, 5)?);
        assert!(!db.prepare("SELECT 1 FROM handoffs")?.exists([])?);
        let old = read(&plan.backup)?;
        assert_eq!(version(&old)?, 5);
        assert_eq!(original, digest(&old, 5)?);
        assert!(inspect(plan.path.clone())?.is_none());
        assert!(apply(&plan).is_err());
        Ok(())
    }

    #[test]
    fn upgrade_refuses_writer_space_and_backup_collision() -> Result<()> {
        let (_tmp, db, mut plan) = legacy()?;
        db.execute_batch("BEGIN IMMEDIATE")?;
        assert!(apply(&plan).is_err());
        db.execute_batch("ROLLBACK")?;
        assert!(!plan.backup.exists());
        let size = plan.needed;
        plan.needed = u64::MAX;
        assert!(apply(&plan).is_err());
        plan.needed = size;
        assert!(!plan.backup.exists());
        mkdir(plan.backup.parent().unwrap())?;
        fs::write(&plan.backup, b"original")?;
        assert!(apply(&plan).is_err());
        assert_eq!(fs::read(&plan.backup)?, b"original");
        assert_eq!(version(&db)?, 5);
        Ok(())
    }

    #[test]
    fn upgrade_rolls_back_partial_schema_and_keeps_verified_backup() -> Result<()> {
        let (_tmp, db, plan) = legacy()?;
        db.execute_batch("CREATE TABLE material_groups(id TEXT)")?;
        let plan = inspect(plan.path)?.unwrap();
        let original = digest(&db, 5)?;
        assert!(apply(&plan).unwrap_err().to_string().contains("迁移失败"));
        assert_eq!(version(&db)?, 5);
        assert_eq!(original, digest(&db, 5)?);
        assert!(!db
            .prepare("SELECT 1 FROM sqlite_schema WHERE name='activities'")?
            .exists([])?);
        assert!(db.prepare("SELECT 1 FROM handoffs")?.exists([])?);
        let old = read(&plan.backup)?;
        verify(&old)?;
        assert_eq!(original, digest(&old, 5)?);
        Ok(())
    }
}
