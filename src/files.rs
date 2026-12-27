use std::{
    ffi::OsStr,
    fs::{self, File, Metadata},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::UNIX_EPOCH,
};

use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub mod extract;
pub mod inventory;
mod operations;
mod platform;
mod scanner;

pub use operations::{execute, preview_move, preview_undo, recover};
pub(crate) use scanner::sensitive;
pub use scanner::{add_root, preview_root, preview_root_cancel, remove_root, scan};

fn text(path: &Path) -> Result<&str> {
    path.to_str().context("路径不是有效的 UTF-8")
}

fn writable(db: &Connection) -> Result<()> {
    ensure!(!crate::db::is_demo(db), "演示库禁止扫描与原件操作");
    Ok(())
}

fn immediate(db: &Connection) -> Result<Transaction<'_>> {
    Ok(Transaction::new_unchecked(
        db,
        TransactionBehavior::Immediate,
    )?)
}

fn valid_component(part: &OsStr) -> bool {
    let Some(s) = part.to_str() else { return false };
    #[cfg(windows)]
    {
        let base = s
            .split('.')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if s.ends_with(['.', ' '])
            || s.contains([':', '"', '?', '*', '>', '<', '|'])
            || matches!(
                base.as_str(),
                "con" | "prn" | "nul" | "aux" | "conin$" | "conout$"
            )
            || ((base.starts_with("com") || base.starts_with("lpt"))
                && base[3..]
                    .chars()
                    .all(|c| c.is_ascii_digit() || "¹²³".contains(c)))
        {
            return false;
        }
    }
    !(s.chars().any(char::is_control) || s.contains(['\u{202e}', '\u{202d}']))
}

fn excluded(part: &OsStr) -> bool {
    if !valid_component(part) {
        return true;
    }
    let name = part.to_string_lossy().to_ascii_lowercase();
    matches!(
        name.as_str(),
        ".git"
            | ".hg"
            | ".svn"
            | ".bzr"
            | ".cache"
            | "__pycache__"
            | "node_modules"
            | ".next"
            | ".gradle"
            | ".cargo"
            | "target"
            | "dist"
            | "build"
            | ".venv"
            | ".ssh"
            | ".aws"
            | ".azure"
            | ".gnupg"
            | ".kube"
            | ".docker"
            | ".netrc"
            | ".npmrc"
            | ".pypirc"
            | ".git-credentials"
            | ".config"
            | "appdata"
            | "known_hosts"
            | "authorized_keys"
            | "keychain"
            | "wallet"
    ) || name.starts_with(".env")
        || name.starts_with("id_rsa")
        || name.starts_with("id_dsa")
        || name.starts_with("id_ed")
        || name.starts_with("id_ecdsa")
        || [
            "credential",
            "secret",
            "token",
            "password",
            "private_key",
            "凭据",
            "密钥",
            "密码",
            "私钥",
            "apikey",
            "api_key",
        ]
        .iter()
        .any(|s| name.contains(s))
        || [
            ".key", ".pem", ".pfx", ".p12", ".ppk", ".kdbx", ".jks", ".db", ".sqlite", ".sqlite3",
            "-wal", "-shm", "-journal",
        ]
        .iter()
        .any(|s| name.ends_with(s))
}

fn validate_components(path: &Path) -> Result<()> {
    for component in path.components() {
        match component {
            Component::ParentDir => bail!("路径越界，不能使用 .."),
            Component::Normal(s) if !valid_component(s) => bail!("路径包含不安全的名称"),
            #[cfg(windows)]
            Component::Prefix(p) => ensure!(
                matches!(
                    p.kind(),
                    std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
                ),
                "仅支持本地盘符路径"
            ),
            _ => {}
        }
    }
    Ok(())
}

fn normalized(path: &Path) -> Result<PathBuf> {
    let path = fs::canonicalize(path)?;
    #[cfg(windows)]
    if let Some(s) = text(&path)?.strip_prefix(r"\\?\") {
        return Ok(PathBuf::from(s));
    }
    Ok(path)
}

fn in_scope(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    return Path::new(&path.to_string_lossy().to_lowercase())
        .starts_with(root.to_string_lossy().to_lowercase());
    #[cfg(not(windows))]
    path.starts_with(root)
}

fn workspace(db: &Connection) -> Option<&Path> {
    db.path()
        .filter(|p| !p.is_empty())
        .and_then(|p| Path::new(p).parent())
}

fn private_area(db: &Connection) -> Result<Option<PathBuf>> {
    workspace(db)
        .and_then(Path::parent)
        .map(normalized)
        .transpose()
}

fn trusted_directory(path: &Path) -> Result<PathBuf> {
    validate_components(path)?;
    let abs = std::path::absolute(path)?;
    for parent in abs.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = fs::symlink_metadata(parent)?;
        ensure!(
            meta.is_dir() && !platform::is_link(&meta),
            "拒绝链接、目录联接或非目录路径"
        );
    }
    let canonical = normalized(&abs)?;
    validate_components(&canonical)?;
    Ok(canonical)
}

fn validate_root(db: &Connection, path: &Path) -> Result<PathBuf> {
    writable(db)?;
    let root = trusted_directory(path)?;
    ensure!(root.parent().is_some(), "请逐个选择项目目录，不可授权整盘");
    ensure!(!root.file_name().is_some_and(excluded)
        && !root.components().any(|c| matches!(c, Component::Normal(s) if matches!(
            s.to_string_lossy().to_ascii_lowercase().as_str(), ".ssh"|".git"|".gnupg"|".aws"|".kube"|".hg"|".svn"))),
            "根目录属于凭据、版本库、缓存或其他排除范围");
    ensure!(
        !private_area(db)?.is_some_and(|p| in_scope(&root, &p)),
        "工作区及其内部目录不能作为索引根"
    );
    Ok(root)
}

fn checked_file(path: &Path) -> Result<File> {
    let file = platform::open_read(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && !platform::is_link(&meta),
        "只能读取普通文件"
    );
    Ok(file)
}

fn modified(meta: &Metadata) -> Result<i64> {
    let d = meta.modified()?;
    Ok(match d.duration_since(UNIX_EPOCH) {
        Ok(val) => val.as_nanos().try_into()?,
        Err(err) => -i64::try_from(err.duration().as_nanos())?,
    })
}

fn can_open(path: &Path, meta: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 != 0 {
            return false;
        }
    }
    meta.is_file()
        && matches!(
            path.extension()
                .and_then(OsStr::to_str)
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "pdf" | "txt" | "md"
        )
}

fn find_path(
    db: &Connection,
    id: &str,
    original: bool,
    selected: Option<&str>,
) -> Result<(PathBuf, Value, Option<PathBuf>)> {
    if !original && !crate::db::is_demo(db) {
        let project = db
            .query_row(
                "SELECT p.path FROM project_paths p JOIN records a ON a.id=p.record_id
             WHERE p.record_id=?1 AND a.kind='project' AND (?2 IS NULL OR p.path=?2)
             AND NOT EXISTS(SELECT 1 FROM roots r WHERE r.path=p.path)
             AND (?2 IS NOT NULL OR NOT EXISTS(SELECT 1 FROM record_files WHERE record_id=?1))
             ORDER BY p.path LIMIT 1",
                params![id, selected],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        if let Some(dir) = project {
            let path = Path::new(&dir);
            ensure!(path.is_absolute(), "项目路径无效");
            let folder = inventory::project_folder(db, path)?;
            return Ok((folder, json!({"path":dir,"original":false}), None));
        }
    }
    let (stored, base, hash) = db
        .query_row(
            "SELECT l.path,r.path,f.content_hash FROM record_files a JOIN locations l ON a.file_id=l.file_id
         JOIN files f ON f.id=l.file_id JOIN roots r ON r.id=l.root_id
         WHERE a.record_id=?1 AND l.state='available' AND (?2 IS NULL OR l.path=?2)
         UNION ALL SELECT path,path,NULL FROM roots WHERE record_id=?1 AND state!='offline'
         AND (?2 IS NULL OR path=?2) LIMIT 1",
            params![id,selected],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?,row.get::<_, Option<String>>(2)?)),
        )
        .optional()?
        .context("路径离线或档案没有可用附件")?;
    let (path, root) = if crate::db::is_demo(db) {
        ensure!(
            base == "demo" && Path::new(&stored).starts_with("demo"),
            "演示附件路径无效"
        );
        validate_components(Path::new(&stored))?;
        let home = workspace(db).context("演示库目录不可用")?;
        (home.join(&stored), home.join(base))
    } else {
        (PathBuf::from(&stored), PathBuf::from(base))
    };
    let root = trusted_directory(&root)?;
    let metadata = fs::symlink_metadata(&path)?;
    ensure!(
        !platform::is_link(&metadata),
        "链接或目录联接仅供排查，禁止打开"
    );
    let target = if metadata.is_dir() {
        trusted_directory(&path)?
    } else {
        let dir = trusted_directory(path.parent().context("路径缺少父目录")?)?;
        ensure!(in_scope(&dir, &root), "附件路径越界");
        if original && can_open(&path, &metadata) {
            let mut file = checked_file(&path)?;
            let (actual, _) = scanner::digest(&mut file, false, &AtomicBool::new(false))?;
            ensure!(Some(actual) == hash, "原件内容已改变，请重新扫描并复核");
            dir.join(path.file_name().context("文件名无效")?)
        } else {
            dir
        }
    };
    ensure!(in_scope(&target, &root), "路径越界");
    let opened = target.is_file();
    let display = if opened || metadata.is_dir() {
        Path::new(&stored)
    } else {
        Path::new(&stored).parent().context("路径缺少父目录")?
    };
    let item = (!opened && metadata.is_file()).then_some(path);
    Ok((target, json!({"path":display,"original":opened}), item))
}

pub fn open(db: &Connection, id: &str, original: bool) -> Result<Value> {
    open_at(db, id, original, None)
}

pub fn open_at(db: &Connection, id: &str, original: bool, selected: Option<&str>) -> Result<Value> {
    let (target, result, item) = find_path(db, id, original, selected)?;
    launch(&target, item.as_deref())?;
    Ok(result)
}

pub fn reveal_project(db: &Connection, id: &str) -> Result<()> {
    let folder = crate::workspace::project_folder(db, id)?;
    launch(&folder, None)
}

pub fn open_inventory(db: &Connection, id: i64, original: bool) -> Result<()> {
    if original {
        let item = inventory::located_file(db, id)?;
        let meta = fs::symlink_metadata(&item)?;
        if can_open(&item, &meta) {
            ensure!(inventory::located_file(db, id)? == item, "文件已变更");
            return launch(&item, None);
        }
    }
    locate_inventory(db, id)
}

pub fn locate_inventory(db: &Connection, id: i64) -> Result<()> {
    let item = inventory::located_file(db, id)?;
    launch(item.parent().context("文件位置无效")?, Some(&item))
}

fn launch(target: &Path, item: Option<&Path>) -> Result<()> {
    #[cfg(windows)]
    let launcher = PathBuf::from(std::env::var_os("SystemRoot").context("找不到系统目录")?)
        .join("explorer.exe");
    #[cfg(not(windows))]
    let launcher = Path::new("/usr/bin/xdg-open");
    let mut command = Command::new(launcher);
    #[cfg(windows)]
    if let Some(path) = item {
        use std::os::windows::process::CommandExt;
        validate_components(path)?;
        ensure!(
            path.is_absolute() && path.parent() == Some(target),
            "文件位置无效"
        );
        command.raw_arg(format!("/select,\"{}\"", text(path)?));
    } else {
        command.arg(target);
    }
    #[cfg(not(windows))]
    {
        let _ = item;
        command.arg(target);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("无法启动文件管理器")?;
    Ok(())
}

#[cfg(test)]
mod tests;
