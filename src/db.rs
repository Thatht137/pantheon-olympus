use anyhow::{bail, ensure, Context, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub mod upgrade;
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/001_core.sql"),
    include_str!("../migrations/002_files.sql"),
    include_str!("../migrations/003_extensions.sql"),
    include_str!("../migrations/004_inventory.sql"),
    include_str!("../migrations/005_collections.sql"),
    include_str!("../migrations/006_updates.sql"),
    include_str!("../migrations/007_workspace.sql"),
    include_str!("../migrations/008_materials.sql"),
    include_str!("../migrations/009_memory.sql"),
    include_str!("../migrations/010_tasks.sql"),
    include_str!("../migrations/011_lookup.sql"),
    include_str!("../migrations/012_worksets.sql"),
];
const APP: i64 = 0x4f4c5950;
const FILE: &str = "olympus.sqlite";

pub fn home() -> Result<PathBuf> {
    if let Some(path) = env::var_os("OLYMPUS_HOME") {
        let dir = PathBuf::from(path);
        ensure!(dir.is_absolute(), "OLYMPUS_HOME 需要绝对路径");
        return Ok(dir);
    }
    #[cfg(windows)]
    {
        let system = env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        let exe = env::current_exe()?;
        let install = exe.components().next().and_then(|part| match part {
            std::path::Component::Prefix(p) => match p.kind() {
                std::path::Prefix::Disk(c) | std::path::Prefix::VerbatimDisk(c) => {
                    Some(c.to_ascii_uppercase())
                }
                _ => None,
            },
            _ => None,
        });
        let drive = install
            .into_iter()
            .chain(*b"ED")
            .find(|c| {
                let root = [*c as u16, b':' as u16, b'\\' as u16, 0];
                !system.eq_ignore_ascii_case(&format!("{}:", *c as char))
                    && unsafe { GetDriveTypeW(root.as_ptr()) == 3 }
            })
            .context("请用 OLYMPUS_HOME 指定非系统盘上的工作区目录")?;
        let user = env::var("USERNAME").context("请设置 OLYMPUS_HOME")?;
        ensure!(
            !user.is_empty()
                && !user.contains(['\\', '/', ':'])
                && !matches!(user.as_str(), "." | ".."),
            "请设置 OLYMPUS_HOME"
        );
        Ok(PathBuf::from(format!(r"{}:\Pantheon", drive as char))
            .join(user)
            .join("workspaces"))
    }
    #[cfg(not(windows))]
    {
        let data = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
            .context("请设置 OLYMPUS_HOME")?;
        Ok(data.join("pantheon/workspaces"))
    }
}

fn validate(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 96
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_'),
        "工作区名称限文字、数字、- 和 _"
    );
    let key = name.to_lowercase();
    ensure!(
        name == key || !matches!(key.as_str(), "demo" | "personal"),
        "保留名请使用小写 demo 或 personal"
    );
    ensure!(
        !matches!(key.as_str(), "con" | "nul" | "prn" | "aux")
            && !(key.len() == 4
                && (key.starts_with("com") || key.starts_with("lpt"))
                && key.ends_with(|c: char| c.is_ascii_digit())),
        "非法设备名"
    );
    Ok(())
}

pub(crate) fn safe_path(path: &Path) -> Result<()> {
    for part in path.ancestors() {
        match fs::symlink_metadata(part) {
            Ok(meta) => {
                ensure!(!meta.is_symlink(), "工作区不允许链接");
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(meta.file_attributes() & 0x400 == 0, "工作区不允许重解析点");
                }
                if meta.is_dir() {
                    ensure!(
                        !part.join(".git").try_exists()?,
                        "工作区不能位于 Git 工作树中"
                    );
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub fn list() -> Result<Vec<String>> {
    let base = home()?;
    safe_path(&base)?;
    if !base.try_exists()? {
        return Ok(vec![]);
    }
    let mut names = vec![];
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != "demo"
            && validate(&name).is_ok()
            && entry.file_type()?.is_dir()
            && entry.path().join(FILE).is_file()
        {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF;",
    )?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    ensure!(
        (0..=MIGRATIONS.len() as i64).contains(&version),
        "工作区版本过新"
    );
    if version as usize == MIGRATIONS.len() {
        return Ok(());
    }
    let tx = db.unchecked_transaction()?;
    apply_steps(&tx, version as usize)?;
    tx.commit()?;
    Ok(())
}
fn apply_steps(tx: &Connection, version: usize) -> Result<()> {
    tx.execute_batch("CREATE TABLE IF NOT EXISTS schema_migrations(version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);")?;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        tx.execute_batch(sql)?;
        tx.execute(
            "INSERT INTO schema_migrations(version) VALUES(?)",
            [index + 1],
        )?;
        tx.pragma_update(None, "user_version", index + 1)?;
    }
    tx.pragma_update(None, "application_id", APP)?;
    Ok(())
}

fn location(name: &str) -> Result<PathBuf> {
    validate(name)?;
    let dir = home()?.join(name);
    ensure!(
        !dir.components()
            .any(|c| c == std::path::Component::ParentDir),
        "工作区路径不能含 .."
    );
    let path = dir.join(FILE);
    safe_path(&path)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        safe_path(&dir.join(format!("{FILE}{suffix}")))?;
    }
    Ok(path)
}

pub fn exists(name: &str) -> Result<bool> {
    Ok(location(name)?.try_exists()?)
}

fn mkdir(dir: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    if dir.to_string_lossy().to_lowercase().contains("onedrive")
        || dir.to_string_lossy().to_lowercase().contains("dropbox")
    {
        eprintln!("注意：工作区可能处于同步目录，请检查同步权限。");
    }
    Ok(())
}

pub fn is_demo(db: &Connection) -> bool {
    db.query_row(
        "SELECT value='demo' FROM settings WHERE key='mode'",
        [],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

fn check(db: &Connection) -> Result<()> {
    let id: i64 = db.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    ensure!(id == APP, "不是 Olympus 工作区");
    Ok(())
}

pub fn open(name: &str, create: bool) -> Result<Connection> {
    let demo = name == "demo";
    let path = location(name)?;
    let dir = path.parent().unwrap();
    let existing = path.try_exists()?;
    if !existing {
        ensure!(create || demo, "工作区不存在，请先 init");
        mkdir(dir)?;
        safe_path(&path)?;
    }
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    if !existing {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let db = Connection::open_with_flags(&path, flags)?;
    db.busy_timeout(Duration::from_secs(5))?;
    let mode = if demo { "demo" } else { "local" };
    if existing {
        check(&db)?;
        let version: usize = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < MIGRATIONS.len() {
            let stored: String =
                db.query_row("SELECT value FROM settings WHERE key='mode'", [], |r| {
                    r.get(0)
                })?;
            ensure!(stored == mode, "工作区类型不匹配");
            ensure!(
                demo,
                "工作区版本 {version}，请先预览 upgrade 并确认升级，或用界面只读查看"
            );
        }
    }
    migrate(&db)?;
    let saved: Option<String> = db
        .query_row("SELECT value FROM settings WHERE key='mode'", [], |r| {
            r.get(0)
        })
        .optional()?;
    if let Some(saved) = saved {
        ensure!(saved == mode, "工作区类型不匹配");
    } else {
        ensure!(
            !existing
                || db.query_row("SELECT COUNT(*) FROM records", [], |r| r.get::<_, usize>(0))? == 0,
            "工作区缺少模式信息"
        );
        let tx = db.unchecked_transaction()?;
        tx.execute("INSERT INTO settings VALUES('mode',?)", [mode])?;
        if demo {
            crate::demo::seed(&tx, dir)?;
        }
        tx.commit()?;
    }
    if demo {
        db.pragma_update(None, "query_only", true)?;
    } else {
        db.pragma_update(None, "journal_mode", "WAL")?;
    }
    Ok(db)
}

fn verify(db: &Connection) -> Result<()> {
    check(db)?;
    db.pragma_update(None, "trusted_schema", false)?;
    ensure!(
        db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))? == "ok",
        "工作区损坏"
    );
    ensure!(
        !db.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "工作区关联损坏"
    );
    Ok(())
}

pub fn snapshot_path(db: &Connection) -> Result<Option<PathBuf>> {
    if is_demo(db) {
        return Ok(None);
    }
    Ok(db
        .query_row(
            "SELECT value FROM settings WHERE key='prometheus'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .map(PathBuf::from))
}

pub fn set_snapshot(db: &Connection, path: Option<&Path>) -> Result<()> {
    ensure!(!is_demo(db), "演示模式不连接外部快照");
    if let Some(path) = path {
        ensure!(path.is_absolute(), "请选择快照绝对路径");
        db.execute(
            "INSERT OR REPLACE INTO settings VALUES('prometheus', ?)",
            [path.to_str().context("路径须为 Unicode")?],
        )?;
    } else {
        db.execute("DELETE FROM settings WHERE key='prometheus'", [])?;
    }
    Ok(())
}

pub fn doctor(db: &Connection) -> Result<serde_json::Value> {
    verify(db)?;
    let version: usize = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let applied: usize = db.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version BETWEEN 1 AND ?",
        [version],
        |r| r.get(0),
    )?;
    ensure!(
        version == MIGRATIONS.len() && version == applied,
        "工作区版本不完整"
    );
    Ok(
        serde_json::json!({"version":env!("CARGO_PKG_VERSION"), "schema":version,
        "integrity":"ok", "foreign_keys":"ok", "demo":is_demo(db), "cloud":false,
        "prometheus":db.prepare("SELECT 1 FROM settings WHERE key='prometheus'")?.exists([])?}),
    )
}

pub fn backup(db: &Connection) -> Result<PathBuf> {
    snapshot(db, "")
}

fn snapshot(db: &Connection, prefix: &str) -> Result<PathBuf> {
    ensure!(!is_demo(db), "演示库无需备份");
    let dir = Path::new(db.path().context("工作区离线")?)
        .parent()
        .unwrap()
        .join("backups");
    let path = dir.join(format!("{prefix}{}.sqlite", uuid::Uuid::new_v4()));
    snapshot_to(db, &path)?;
    Ok(path)
}

fn snapshot_to(db: &Connection, path: &Path) -> Result<()> {
    safe_path(path)?;
    let dir = path.parent().context("备份路径无效")?;
    mkdir(dir)?;
    let temp = tempfile::NamedTempFile::new_in(dir)?.into_temp_path();
    db.backup(rusqlite::DatabaseName::Main, &temp, None)?;
    {
        let copy = Connection::open(&temp)?;
        copy.pragma_update(None, "journal_mode", "DELETE")?;
        verify(&copy)?;
    }
    temp.persist_noclobber(path)?;
    Ok(())
}

pub fn restore(name: &str, source: &Path) -> Result<()> {
    ensure!(name != "demo", "不能向演示库恢复数据");
    let path = location(name)?;
    ensure!(!path.try_exists()?, "恢复仅允许使用新工作区");
    let src = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    verify(&src)?;
    if is_demo(&src) {
        bail!("不允许导入演示库");
    }
    let mode: String = src.query_row("SELECT value FROM settings WHERE key='mode'", [], |r| {
        r.get(0)
    })?;
    ensure!(mode == "local", "备份模式不匹配");
    let dir = path.parent().unwrap();
    mkdir(dir)?;
    let temp = tempfile::NamedTempFile::new_in(dir)?.into_temp_path();
    src.backup(rusqlite::DatabaseName::Main, &temp, None)?;
    {
        let db = Connection::open(&temp)?;
        migrate(&db)?;
        db.execute(
            "UPDATE records SET privacy='local' WHERE privacy!='local'",
            [],
        )?;
        db.execute("DELETE FROM settings WHERE key!='mode'", [])?;
        db.execute_batch("DELETE FROM handoffs; DELETE FROM task_trust; DELETE FROM git_snapshot; DELETE FROM review_sources;
              INSERT INTO settings VALUES('watch_inventory','off');
              UPDATE project_state SET git_enabled=0;
              UPDATE task_runs SET state='unknown' WHERE state IN ('running','starting','stopping');")?;
        db.pragma_update(None, "journal_mode", "DELETE")?;
        doctor(&db)?;
    }
    temp.persist_noclobber(path)?;
    Ok(())
}
