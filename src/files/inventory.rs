use super::{
    excluded, immediate, in_scope, modified, normalized, platform, private_area, text,
    trusted_directory, validate_components, writable,
};
use anyhow::{ensure, Context, Result};
use chrono::{DateTime, Local, Utc};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, File, Metadata, ReadDir},
    io,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub mod watch;

const MARKER: &str = ".olympusignore";

fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn unavailable(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::*;
        let mask = FILE_ATTRIBUTE_HIDDEN
            | FILE_ATTRIBUTE_SYSTEM
            | FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_UNPINNED;
        if meta.file_attributes() & mask != 0 {
            return true;
        }
    }
    platform::is_link(meta)
}

fn sensitive_parent(path: &Path) -> bool {
    path.ancestors().filter_map(Path::file_name).any(|s| {
        matches!(
            s.to_string_lossy().to_ascii_lowercase().as_str(),
            ".git"
                | ".hg"
                | ".svn"
                | ".ssh"
                | ".aws"
                | ".azure"
                | ".gnupg"
                | ".kube"
                | ".docker"
                | ".config"
                | ".codex"
                | ".claude"
                | ".cache"
                | ".local"
                | ".mozilla"
                | ".thunderbird"
                | "node_modules"
                | "__pycache__"
                | "$recycle.bin"
                | "system volume information"
        )
    })
}

fn directory_excluded(path: &Path, root: &Path) -> Result<bool> {
    let Some(name) = path.file_name() else {
        return Ok(true);
    };
    let lower = name.to_string_lossy().to_ascii_lowercase();
    if lower.starts_with('.')
        || matches!(
            lower.as_str(),
            "$recycle.bin"
                | "system volume information"
                | "onedrivetemp"
                | "__macosx"
                | "cmakefiles"
                | "cmake-build-debug"
                | "cmake-build-release"
                | "__pypackages__"
        )
    {
        return Ok(true);
    }
    let markers: &[&str] = match lower.as_str() {
        "target" => &["Cargo.toml", "pom.xml", "build.sbt"],
        "build" | "dist" => &[
            "CMakeLists.txt",
            "package.json",
            "pyproject.toml",
            "setup.py",
            "build.gradle",
            "build.gradle.kts",
            "Cargo.toml",
        ],
        "venv" => return present(&path.join("pyvenv.cfg")),
        "appdata" => return Ok(present(&path.join("Roaming"))? || present(&path.join("LocalLow"))?),
        _ => return Ok(excluded(name)),
    };
    // 仅凭普通目录名称不能断定它是构建产物。
    if path != root {
        if let Some(parent) = path.parent() {
            for marker in markers {
                if present(&parent.join(marker))? {
                    return Ok(true);
                }
            }
        }
    }
    for marker in [
        "CACHEDIR.TAG",
        ".rustc_info.json",
        "CMakeCache.txt",
        "build.ninja",
    ] {
        if present(&path.join(marker))? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn file_excluded(name: &OsStr) -> bool {
    if excluded(name) {
        return true;
    }
    let name = name.to_string_lossy();
    name.starts_with('.')
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "desktop.ini"
                | "ntuser.dat"
                | "usrclass.dat"
                | "pagefile.sys"
                | "hiberfil.sys"
                | "swapfile.sys"
                | "cookies"
                | "login data"
                | "web data"
                | "local state"
                | "key4.db"
                | "logins.json"
                | "auth.json"
                | "secrets.json"
                | "keystore"
                | "credentials"
        )
}

#[cfg(windows)]
fn local(path: &Path) -> Result<()> {
    use std::path::Prefix;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let Some(Component::Prefix(p)) = path.components().next() else {
        anyhow::bail!("仅支持本地盘符");
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = p.kind() else {
        anyhow::bail!("仅支持本地盘符");
    };
    let volume = [u16::from(letter), 58, 92, 0];
    ensure!(
        matches!(unsafe { GetDriveTypeW(volume.as_ptr()) }, 2 | 3 | 6),
        "不支持网络盘或离线盘"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
fn local(path: &Path) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::uninit();
    if unsafe { libc::statfs(name.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    // 只允许常用本机文件系统。后续遍历不跨设备。
    let kind = unsafe { stat.assume_init() }.f_type;
    ensure!(
        matches!(
            kind,
            0xef53
                | 0x9123683e
                | 0x58465342
                | 0x794c7630
                | 0x01021994
                | 0xf2f52010
                | 0x4d44
                | 0x2011bab0
                | 0x5346544e
                | 0x2fc12fc1
                | 0x3153464a
                | 0x73717368
                | 0xca451a4e
        ),
        "不支持网络盘或此文件系统"
    );
    Ok(())
}

struct Source {
    path: PathBuf,
    single: bool,
    private: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    device: u64,
}

impl Source {
    fn check(db: &Connection, path: &Path) -> Result<Self> {
        validate_components(path)?;
        let abs = std::path::absolute(path)?;
        let parent = abs.parent().context("请选择目录或单个文件，不能索引整盘")?;
        #[cfg(windows)]
        local(&abs)?;
        ensure!(!sensitive_parent(parent), "私人配置目录不能作为来源");
        let dir = trusted_directory(parent)?;
        let candidate = dir.join(abs.file_name().context("缺少文件名")?);
        let meta = fs::symlink_metadata(&candidate)?;
        ensure!(!unavailable(&meta), "来源隐藏、离线或为链接");
        let single = meta.is_file();
        let source = if single {
            ensure!(path.is_absolute(), "请明确指定单文件绝对路径");
            ensure!(
                !present(&dir.join(MARKER))?
                    && (dir.parent().is_none()
                        || (!unavailable(&fs::symlink_metadata(&dir)?)
                            && !directory_excluded(&dir, &dir)?)),
                "单文件的父目录已排除"
            );
            let path = normalized(&candidate)?;
            ensure!(
                !file_excluded(path.file_name().context("文件名无效")?),
                "文件属于排除范围"
            );
            path
        } else {
            ensure!(meta.is_dir(), "请选择本地目录或普通文件");
            trusted_directory(&candidate)?
        };
        #[cfg(target_os = "linux")]
        local(&source)?;
        let private = private_area(db)?;
        ensure!(
            !private.as_ref().is_some_and(|p| in_scope(&source, p)),
            "禁止索引工作区"
        );
        ensure!(!sensitive_parent(&source), "私人配置目录不能作为来源");
        if !single {
            ensure!(
                !directory_excluded(&source, &source)? && !present(&source.join(MARKER))?,
                "该目录已排除"
            );
        }
        Ok(Self {
            path: source,
            single,
            private,
            #[cfg(target_os = "linux")]
            device: std::os::unix::fs::MetadataExt::dev(&meta),
        })
    }

    fn kind(&self) -> &'static str {
        if self.single {
            "file"
        } else {
            "directory"
        }
    }

    fn accepts(&self, meta: &Metadata) -> bool {
        #[cfg(target_os = "linux")]
        if std::os::unix::fs::MetadataExt::dev(meta) != self.device {
            return false;
        }
        !unavailable(meta)
    }

    fn register(&self, db: &Connection) -> Result<i64> {
        let mut stmt =
            db.prepare("SELECT id,path,kind FROM inventory_sources ORDER BY path=? DESC")?;
        let mut rows = stmt.query([text(&self.path)?])?;
        while let Some(row) = rows.next()? {
            let path = PathBuf::from(row.get::<_, String>(1)?);
            let inside = in_scope(&self.path, &path);
            let outside = in_scope(&path, &self.path);
            if inside && outside {
                ensure!(
                    row.get::<_, String>(2)? == self.kind(),
                    "来源类型已变更，请重新授权"
                );
                return Ok(row.get(0)?);
            }
            ensure!(!inside && !outside, "目录与现有来源重叠");
        }
        Ok(db
            .prepare("INSERT INTO inventory_sources(path,kind) VALUES(?1,?2)")?
            .insert(params![text(&self.path)?, self.kind()])?)
    }
}

pub fn track_project(db: &Connection, root_id: &str) -> Result<bool> {
    let path: String =
        db.query_row("SELECT path FROM roots WHERE id=?", [root_id], |r| r.get(0))?;
    let folder = Source::check(db, Path::new(&path))?;
    ensure!(!folder.single, "项目目录已变更");
    let mut parents = vec![];
    let mut stmt=db.prepare("SELECT s.id,s.path,m.root_id FROM inventory_sources s LEFT JOIN project_inventory m ON s.id=m.source_id")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let old = PathBuf::from(row.get::<_, String>(1)?);
        let inside = in_scope(&folder.path, &old);
        let outside = in_scope(&old, &folder.path);
        if !(inside || outside) {
            continue;
        }
        if (inside && outside) || row.get::<_, Option<String>>(2)?.is_none() {
            return Ok(false);
        }
        if inside {
            parents.push(row.get::<_, i64>(0)?)
        }
    }
    let id = db
        .prepare("INSERT INTO inventory_sources(path,kind) VALUES(?,'directory')")?
        .insert([&path])?;
    db.execute(
        "INSERT INTO project_inventory VALUES(?,?)",
        params![root_id, id],
    )?;
    if !parents.is_empty() {
        // 保留已登记的文件身份，将子目录交给独立的项目。
        let prefix = format!("{path}{}", std::path::MAIN_SEPARATOR);
        for parent in &parents {
            db.execute("UPDATE inventory_directories SET source_id=?1 WHERE source_id=?2 AND (path=?3 OR substr(path,1,length(?4))=?4)",
                params![id,parent,path,prefix])?;
            db.execute("UPDATE inventory_refs SET source_id=?1 WHERE source_id=?2 AND (directory=?3 OR substr(directory,1,length(?4))=?4)",
                params![id,parent,path,prefix])?;
        }
        for key in parents.into_iter().chain([id]) {
            db.execute("UPDATE inventory_sources SET (files,bytes)=(SELECT count(*),coalesce(sum(i.size),0)
                FROM inventory_directories d JOIN inventory_items i ON i.directory_id=d.id WHERE d.source_id=?1),
                revision=revision+1 WHERE id=?1",[key])?;
        }
    }
    Ok(true)
}

struct Folder {
    path: PathBuf,
    _guard: File,
    entries: ReadDir,
    id: Option<usize>,
}

impl Folder {
    fn open(path: PathBuf) -> Result<Self> {
        let guard = platform::guard_directory(&path)?;
        let entries = fs::read_dir(&path)?;
        Ok(Self {
            path,
            _guard: guard,
            entries,
            id: None,
        })
    }

    fn child(path: PathBuf, source: &Source) -> Result<Option<Self>> {
        if source.private.as_ref().is_some_and(|p| in_scope(&path, p))
            || directory_excluded(&path, &source.path)?
            || present(&path.join(MARKER))?
        {
            return Ok(None);
        }
        Ok(Some(Self::open(path)?))
    }
}

#[derive(Default)]
struct Totals {
    files: usize,
    bytes: u64,
    excluded: usize,
    errors: usize,
}

impl Totals {
    fn report(&self, cancelled: bool) -> Value {
        json!({"files":self.files,"bytes":self.bytes,"excluded":self.excluded,
            "errors":self.errors,"cancelled":cancelled})
    }
}

struct Pending {
    title: String,
    size: u64,
    mtime: i64,
    replaced: Option<i64>,
}

struct Directory {
    path: String,
    id: Option<i64>,
    old: HashMap<String, (i64, u64, i64)>,
    pending: Vec<Pending>,
}

struct Writer<'a> {
    db: &'a Connection,
    unseen: HashMap<PathBuf, i64>,
    folders: Vec<Directory>,
    totals: Totals,
}

impl Writer<'_> {
    fn directory(&mut self, path: &Path) -> Result<usize> {
        let id = self.unseen.remove(path);
        let mut old = HashMap::new();
        if let Some(key) = id {
            let mut stmt = self.db.prepare_cached(
                "SELECT id,title,size,modified_ns FROM inventory_items WHERE directory_id=?",
            )?;
            let mut items = stmt.query([key])?;
            while let Some(row) = items.next()? {
                old.insert(row.get(1)?, (row.get(0)?, row.get(2)?, row.get(3)?));
            }
        }
        self.folders.push(Directory {
            path: text(path)?.to_owned(),
            id,
            old,
            pending: Vec::new(),
        });
        Ok(self.folders.len() - 1)
    }

    fn file(&mut self, dir: usize, name: &OsStr, meta: &Metadata, mtime: i64) -> Result<()> {
        let title = name.to_str().context("文件名无效")?;
        let folder = &mut self.folders[dir];
        let old = folder.old.remove(title);
        let size = meta.len();
        if !matches!(old,Some((_,bytes,time)) if size==bytes && mtime==time) {
            folder.pending.push(Pending {
                title: title.to_owned(),
                size,
                mtime,
                replaced: old.map(|o| o.0),
            });
        }
        self.totals.files += 1;
        self.totals.bytes += size;
        Ok(())
    }

    fn save(
        &self,
        db: &Connection,
        source: i64,
        baseline: bool,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let mut remove = db.prepare("DELETE FROM inventory_items WHERE id=?")?;
        let mut insert = db.prepare(
            "INSERT INTO inventory_items(directory_id,title,size,modified_ns) VALUES(?,?,?,?)",
        )?;
        let mut directory =
            db.prepare("INSERT INTO inventory_directories(source_id,path) VALUES(?,?)")?;
        let mut recent = db.prepare("INSERT INTO inventory_recent(item_id,change) VALUES(?,?)")?;
        let mut updates = Vec::new();
        if self.totals.errors == 0 {
            for id in self.unseen.values() {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(());
                }
                db.execute("DELETE FROM inventory_directories WHERE id=?", [id])?;
            }
        }
        for folder in &self.folders {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            if self.totals.errors == 0 {
                for (id, _, _) in folder.old.values() {
                    remove.execute([id])?;
                }
            }
            let dir = match folder.id {
                Some(id) => id,
                None => directory.insert(params![source, folder.path])?,
            };
            for file in &folder.pending {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if let Some(id) = file.replaced {
                    remove.execute([id])?;
                }
                let id = insert.insert(params![dir, file.title, file.size, file.mtime])?;
                updates.push((
                    file.mtime,
                    id,
                    if baseline {
                        "baseline"
                    } else if file.replaced.is_some() {
                        "modified"
                    } else {
                        "added"
                    },
                ));
            }
        }
        updates.sort_unstable();
        let capacity = if baseline { 512 } else { updates.len() };
        for (_, id, change) in updates.iter().skip(updates.len().saturating_sub(capacity)) {
            recent.execute(params![id, change])?;
        }
        if !updates.is_empty() {
            db.execute("DELETE FROM inventory_recent WHERE seq IN
                (SELECT seq FROM inventory_recent WHERE change='baseline' ORDER BY seq DESC LIMIT -1 OFFSET 2048)",[])?;
        }
        Ok(())
    }

    fn walk(
        &mut self,
        source: &Source,
        cancel: &AtomicBool,
        before: Option<(i64, i64)>,
    ) -> Result<()> {
        if source.single {
            let path = &source.path;
            let meta = fs::symlink_metadata(path)?;
            ensure!(meta.is_file() && source.accepts(&meta), "文件状态已变更");
            let id = self.directory(path.parent().context("文件位置无效")?)?;
            return self.file(
                id,
                path.file_name().context("文件名无效")?,
                &meta,
                modified(&meta)?,
            );
        }
        // 栈中仅保留当前路径上的目录，避免收集整棵文件树。
        let mut stack = vec![Folder::open(source.path.clone())?];
        let project = if let Some((id, _)) = before {
            self.db
                .prepare("SELECT 1 FROM project_inventory WHERE source_id=?")?
                .exists([id])?
        } else {
            false
        };
        let boundaries = if project {
            super::scanner::boundaries(self.db, &source.path)?
        } else {
            vec![]
        };
        let mut check = 0;
        while let Some(folder) = stack.last_mut() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if check == 256 && before.is_some() {
                ensure!(
                    revision(self.db, &source.path)? == before,
                    "目录权限或版本已变化"
                );
                check = 0;
            }
            check += 1;
            let Some(next) = folder.entries.next() else {
                stack.pop();
                continue;
            };
            let Ok(entry) = next else {
                self.totals.errors += 1;
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                self.totals.errors += 1;
                continue;
            };
            if !source.accepts(&meta) {
                self.totals.excluded += 1;
            } else if meta.is_dir() {
                if project
                    && (excluded(&entry.file_name())
                        || boundaries.iter().any(|p| in_scope(&entry.path(), p)))
                {
                    self.totals.excluded += 1;
                    continue;
                }
                match Folder::child(entry.path(), source) {
                    Ok(Some(dir)) => stack.push(dir),
                    Ok(None) => self.totals.excluded += 1,
                    Err(_) => self.totals.errors += 1,
                }
            } else if meta.is_file() && !file_excluded(&entry.file_name()) {
                let Ok(mtime) = modified(&meta) else {
                    self.totals.errors += 1;
                    continue;
                };
                let id = match folder.id {
                    Some(id) => id,
                    None => {
                        let id = self.directory(&folder.path)?;
                        folder.id = Some(id);
                        id
                    }
                };
                self.file(id, &entry.file_name(), &meta, mtime)?;
            } else {
                self.totals.excluded += 1;
            }
        }
        Ok(())
    }
}

pub fn index(db: &Connection, path: &Path, cancel: &AtomicBool) -> Result<Value> {
    update(db, path, None, cancel)
}

fn revision(db: &Connection, path: &Path) -> Result<Option<(i64, i64)>> {
    Ok(db
        .query_row(
            "SELECT id,revision FROM inventory_sources WHERE path=?",
            [text(path)?],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

fn update(
    db: &Connection,
    path: &Path,
    expected: Option<i64>,
    cancel: &AtomicBool,
) -> Result<Value> {
    writable(db)?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(Totals::default().report(true));
    }
    let source = Source::check(db, path)?;
    let before = revision(db, &source.path)?;
    if let Some(id) = expected {
        ensure!(before.is_some_and(|s| s.0 == id), "来源已移除");
    }
    let mut unseen = HashMap::new();
    if let Some((id, _)) = before {
        let mut stmt = db.prepare("SELECT path,id FROM inventory_directories WHERE source_id=?")?;
        let mut dirs = stmt.query([id])?;
        while let Some(r) = dirs.next()? {
            unseen.insert(PathBuf::from(r.get::<_, String>(0)?), r.get(1)?);
        }
    }
    // 遍历期间不占写锁。提交前核对来源与版本。
    let mut writer = Writer {
        db,
        unseen,
        folders: Vec::new(),
        totals: Totals::default(),
    };
    writer.walk(&source, cancel, before)?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(writer.totals.report(true));
    }
    let latest = Source::check(db, path)?;
    ensure!(
        source.path == latest.path && source.kind() == latest.kind(),
        "来源已变化"
    );
    let tx = immediate(db)?;
    ensure!(
        revision(&tx, &source.path)? == before,
        "来源已变化，请重新刷新"
    );
    let id = source.register(&tx)?;
    let first = before.is_none()
        || before.is_some_and(|(_, rev)| rev == 0)
            && tx
                .prepare("SELECT 1 FROM project_inventory WHERE source_id=?")?
                .exists([id])?;
    writer.save(&tx, id, first, cancel)?;
    let mut totals = writer.totals;
    if cancel.load(Ordering::Relaxed) {
        tx.rollback()?;
        return Ok(totals.report(true));
    }
    if totals.errors > 0 {
        (totals.files,totals.bytes)=tx.query_row(
            "SELECT count(*),coalesce(sum(i.size),0) FROM inventory_directories d JOIN inventory_items i
             ON i.directory_id=d.id WHERE d.source_id=?",[id],|r|Ok((r.get(0)?,r.get(1)?)))?;
    }
    tx.execute(
        "UPDATE inventory_sources SET files=?1,bytes=?2,excluded=?3,errors=?4,
         revision=revision+1,updated_at=CURRENT_TIMESTAMP WHERE id=?5",
        params![
            totals.files,
            totals.bytes,
            totals.excluded,
            totals.errors,
            id
        ],
    )?;
    tx.commit()?;
    Ok(totals.report(false))
}

pub fn count(db: &Connection) -> Result<usize> {
    writable(db)?;
    Ok(db.query_row(
        "SELECT COALESCE(sum(files),0) FROM inventory_sources",
        [],
        |r| r.get(0),
    )?)
}

pub fn sources(db: &Connection) -> Result<Value> {
    writable(db)?;
    let mut query = db.prepare(
        "SELECT id,path,kind,files,bytes,excluded,errors,datetime(updated_at,'localtime')
        FROM inventory_sources ORDER BY id",
    )?;
    let rows=query.query_map([],|r|Ok(json!({
        "id":r.get::<_,i64>(0)?,"path":r.get::<_,String>(1)?,"kind":r.get::<_,String>(2)?,
        "files":r.get::<_,usize>(3)?,"bytes":r.get::<_,u64>(4)?,"excluded":r.get::<_,usize>(5)?,
        "errors":r.get::<_,usize>(6)?,"updated_at":r.get::<_,String>(7)?
    })))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}

fn filter(query: &str) -> (String, Vec<rusqlite::types::Value>) {
    let mut args = Vec::new();
    let mut conditions = Vec::new();
    for word in query.split_whitespace() {
        let word = word.to_ascii_lowercase();
        #[cfg(windows)]
        let word = word.replace('/', "\\");
        let n = args.len() + 1;
        if word.contains(std::path::MAIN_SEPARATOR) {
            args.push(word.into());
            args.push(std::path::MAIN_SEPARATOR.to_string().into());
            let sep = n + 1;
            conditions.push(format!(
                "EXISTS(SELECT 1 FROM inventory_directories d WHERE d.id=i.directory_id
                AND instr(lower(rtrim(d.path,?{sep})||?{sep}||i.title),?{n})>0)"
            ));
        } else {
            args.push(word.into());
            conditions.push(format!(
                "(instr(lower(i.title),?{n})>0 OR i.directory_id IN
                (SELECT id FROM inventory_directories WHERE instr(lower(path),?{n})>0))"
            ));
        }
    }
    let predicate = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };
    (predicate, args)
}

pub fn list(db: &Connection, query: &str, offset: usize, limit: usize) -> Result<Value> {
    writable(db)?;
    let tx = db.unchecked_transaction()?;
    let (predicate, args) = filter(query);
    let (mut total,updated_at):(usize,String)=tx.query_row(
        "SELECT COALESCE(sum(files),0),COALESCE(datetime(max(updated_at),'localtime'),'') FROM inventory_sources",
        [],|r|Ok((r.get(0)?,r.get(1)?)))?;
    if !args.is_empty() {
        total = tx.query_row(
            &format!("SELECT count(*) FROM inventory_items i {predicate}"),
            params_from_iter(args.iter()),
            |r| r.get(0),
        )?;
    }
    let rows = if offset < total && limit != 0 {
        page_rows(&tx, &predicate, args, offset, limit)?
    } else {
        Vec::new()
    };
    tx.commit()?;
    Ok(json!({"total":total,"offset":offset,"updated_at":updated_at,"rows":rows}))
}

pub(crate) fn first_matches(db: &Connection, query: &str, limit: usize) -> Result<Vec<Value>> {
    writable(db)?;
    let (predicate, args) = filter(query);
    page_rows(db, &predicate, args, 0, limit)
}

fn page_rows(
    db: &Connection,
    predicate: &str,
    mut args: Vec<rusqlite::types::Value>,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    args.push((limit.min(1000) as i64).into());
    args.push(i64::try_from(offset)?.into());
    // 先截取页内文件，再为这些行拼接目录。
    let sql = format!(
        "SELECT page.id,page.title,d.path,page.size,page.modified_ns FROM
            (SELECT i.id,i.title,i.directory_id,i.size,i.modified_ns FROM inventory_items i
             {predicate} ORDER BY i.id LIMIT ? OFFSET ?) page
            JOIN inventory_directories d ON d.id=page.directory_id ORDER BY page.id"
    );
    let mut stmt = db.prepare(&sql)?;
    let mut page = stmt.query(params_from_iter(args.iter()))?;
    while let Some(row) = page.next()? {
        let title: String = row.get(1)?;
        let path = PathBuf::from(row.get::<_, String>(2)?).join(&title);
        let date = DateTime::<Utc>::from_timestamp_nanos(row.get(4)?).with_timezone(&Local);
        rows.push(json!({
            "id":row.get::<_,i64>(0)?,"title":title,"path":path,"size":row.get::<_,u64>(3)?,
            "modified":date.format("%Y-%m-%d %H:%M:%S").to_string()
        }));
    }
    Ok(rows)
}

#[derive(Clone, Default)]
pub struct Since {
    session: String,
    pub end: Option<i64>,
    pub anchor: Option<i64>,
}

impl Since {
    pub fn begin() -> Self {
        Self {
            session: uuid::Uuid::new_v4().to_string(),
            ..Self::default()
        }
    }
    pub fn advance(&mut self, db: &Connection) -> Result<()> {
        self.end = Some(db.query_row(
            "SELECT coalesce(max(seq),0) FROM inventory_recent",
            [],
            |r| r.get(0),
        )?);
        Ok(())
    }
    pub fn arrivals(&self, db: &Connection) -> Result<usize> {
        Ok(db.query_row(
            "SELECT count(*) FROM inventory_recent WHERE seq>? AND change!='baseline'",
            [self.end],
            |r| r.get(0),
        )?)
    }
    pub fn mark(&self, db: &Connection, seq: i64) -> Result<()> {
        if crate::workspace::preference(db, "history")?.as_deref() == Some("off") {
            return Ok(());
        }
        db.execute(
            "INSERT OR IGNORE INTO activity_reads(device,seq,session)
            SELECT ?,seq,? FROM inventory_recent WHERE seq=? AND seq<=?",
            params![crate::workspace::device(), self.session, seq, self.end],
        )?;
        Ok(())
    }
}

pub fn recent(db: &Connection, query: &str, offset: usize, limit: usize) -> Result<Value> {
    changes(db, query, offset, limit, None)
}

pub fn changes(
    db: &Connection,
    query: &str,
    mut offset: usize,
    limit: usize,
    since: Option<&Since>,
) -> Result<Value> {
    writable(db)?;
    let tx = db.unchecked_transaction()?;
    let (mut where_clause, mut args) = filter(query);
    if let Some(window) = since {
        where_clause.push_str(if where_clause.is_empty() {
            " WHERE "
        } else {
            " AND "
        });
        where_clause.push_str(
            "c.change!='baseline' AND c.seq<=? AND NOT EXISTS(
                SELECT 1 FROM activity_reads a WHERE a.device=? AND a.seq=c.seq AND a.session!=?)",
        );
        args.push(window.end.context("更新窗口尚未打开")?.into());
        args.push(crate::workspace::device().into());
        args.push(window.session.clone().into());
    }
    let from = format!(
        "FROM inventory_recent c JOIN inventory_items i ON i.id=c.item_id
        JOIN inventory_directories d ON d.id=i.directory_id {where_clause}"
    );
    if let Some(seq) = since.and_then(|w| w.anchor) {
        let pos: usize = tx.query_row(
            &format!("SELECT count(*) {from} AND c.seq>{seq}"),
            params_from_iter(args.iter()),
            |r| r.get(0),
        )?;
        let n = limit.clamp(1, 1000);
        offset = pos / n * n;
    }
    let total: usize = tx.query_row(
        &format!("SELECT count(*) {from}"),
        params_from_iter(args.iter()),
        |r| r.get(0),
    )?;
    let updated_at: String = tx.query_row(
        "SELECT coalesce(datetime(max(updated_at),'localtime'),'') FROM inventory_sources",
        [],
        |r| r.get(0),
    )?;
    args.push((limit.min(1000) as i64).into());
    args.push(i64::try_from(offset)?.into());
    let rows = {
        let mut stmt = tx.prepare(&format!(
            "SELECT i.id,i.title,d.path,i.size,i.modified_ns,c.change,c.seq {from}
            ORDER BY c.change='baseline', CASE WHEN c.change!='baseline' THEN c.seq END DESC,
            i.modified_ns DESC,c.seq DESC LIMIT ? OFFSET ?"
        ))?;
        let result=stmt.query_map(params_from_iter(args.iter()),|row| {
            let title:String=row.get(1)?;
            let path=PathBuf::from(row.get::<_,String>(2)?).join(&title);
            let date=DateTime::<Utc>::from_timestamp_nanos(row.get(4)?).with_timezone(&Local);
            Ok(json!({"id":row.get::<_,i64>(0)?,"title":title,"path":path,"size":row.get::<_,u64>(3)?,
                "modified":date.format("%Y-%m-%d %H:%M:%S").to_string(),"change":row.get::<_,String>(5)?,"seq":row.get::<_,i64>(6)?}))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        result
    };
    tx.commit()?;
    Ok(json!({"total":total,"offset":offset,"updated_at":updated_at,"rows":rows}))
}

pub(crate) fn project_folder(db: &Connection, path: &Path) -> Result<PathBuf> {
    let source = Source::check(db, path)?;
    ensure!(!source.single, "项目路径必须是目录");
    Ok(source.path)
}

pub fn link(db: &Connection, record: &str, item: i64) -> Result<()> {
    writable(db)?;
    let n = db.execute(
        "INSERT INTO inventory_refs(record_id,source_id,directory,title,size,modified_ns)
         SELECT ?1,d.source_id,d.path,i.title,i.size,i.modified_ns FROM inventory_items i
         JOIN inventory_directories d ON d.id=i.directory_id WHERE i.id=?2",
        params![record, item],
    )?;
    ensure!(n == 1, "目录索引已变更");
    Ok(())
}

pub fn linked_item(db: &Connection, reference: i64) -> Result<i64> {
    // 交接时仍须匹配收藏时的文件版本。
    db.query_row(
        "SELECT i.id FROM inventory_refs a
         JOIN inventory_directories d ON d.source_id=a.source_id AND d.path=a.directory
         JOIN inventory_items i ON i.directory_id=d.id AND i.title=a.title
           AND i.size=a.size AND i.modified_ns=a.modified_ns WHERE a.id=?",
        [reference],
        |r| r.get(0),
    )
    .optional()?
    .context("原件已变化或离线")
}

pub fn current_item(db: &Connection, reference: i64) -> Result<i64> {
    db.query_row(
        "SELECT i.id FROM inventory_refs a
        JOIN inventory_directories d ON d.source_id=a.source_id AND d.path=a.directory
        JOIN inventory_items i ON i.directory_id=d.id AND i.title=a.title WHERE a.id=?",
        [reference],
        |r| r.get(0),
    )
    .optional()?
    .context("原件离线或已移走")
}

fn suggested_files(
    db: &Connection,
    record: &str,
    query: &str,
    offset: usize,
    limit: usize,
) -> Result<Value> {
    let mut args = vec![record.to_owned()];
    let mut predicate = String::from("a.suggestion=?1");
    for word in query.split_whitespace() {
        args.push(word.to_ascii_lowercase().replace('\\', "/"));
        predicate.push_str(&format!(
            " AND instr(lower(replace(d.path,'\\','/')||'/'||i.title||' '||a.subject),?{})>0",
            args.len()
        ));
    }
    let from = format!(
        "FROM suggestion_items a JOIN inventory_items i ON a.item_id=i.id
        JOIN inventory_directories d ON d.id=i.directory_id WHERE {predicate}"
    );
    let tx = db.unchecked_transaction()?;
    let total: usize = tx.query_row(
        &format!("SELECT count(*) {from}"),
        params_from_iter(&args),
        |r| r.get(0),
    )?;
    let rows = {
        let mut stmt = tx.prepare(&format!(
            "SELECT i.id,i.title,d.path,i.size,i.modified_ns,a.subject,a.locator {from}
            ORDER BY i.title COLLATE NOCASE,i.id LIMIT {} OFFSET {offset}",
            limit.min(1000)
        ))?;
        let data=stmt.query_map(params_from_iter(&args),|r|{
            let title:String=r.get(1)?;
            let path=PathBuf::from(r.get::<_,String>(2)?).join(&title);
            let date=DateTime::<Utc>::from_timestamp_nanos(r.get(4)?).with_timezone(&Local);
            Ok(json!({"id":r.get::<_,i64>(0)?,"title":title,"path":path,"size":r.get::<_,u64>(3)?,
                "modified":date.format("%Y-%m-%d %H:%M:%S").to_string(),
                "subject":r.get::<_,String>(5)?,"locator":r.get::<_,String>(6)?}))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        data
    };
    tx.commit()?;
    Ok(json!({"total":total,"offset":offset,"rows":rows}))
}

pub fn collection(
    db: &Connection,
    record: &str,
    query: &str,
    offset: usize,
    limit: usize,
) -> Result<Value> {
    writable(db)?;
    if record.starts_with("draft:") {
        return suggested_files(db, record, query, offset, limit);
    }
    let tx = db.unchecked_transaction()?;
    let mut predicate = String::from("(?1='' OR record_id=?1)");
    let mut args = vec![record.to_owned()];
    for word in query.split_whitespace() {
        args.push(word.to_ascii_lowercase().replace('\\', "/"));
        predicate.push_str(&format!(
            " AND instr(lower(replace(directory,'\\','/')||'/'||title),?{})>0",
            args.len()
        ));
    }
    let source = format!(
        "SELECT min(id) AS ref,directory,title,size,modified_ns FROM inventory_refs
         WHERE {predicate} GROUP BY directory,title"
    );
    let total: usize = tx.query_row(
        &format!("SELECT count(*) FROM ({source})"),
        params_from_iter(&args),
        |r| r.get(0),
    )?;
    let mut rows = Vec::new();
    if offset < total && limit != 0 {
        let sql = format!(
            "{source} ORDER BY title COLLATE NOCASE,directory LIMIT {} OFFSET {offset}",
            limit.min(1000)
        );
        let mut stmt = tx.prepare(&sql)?;
        let mut page = stmt.query(params_from_iter(&args))?;
        while let Some(r) = page.next()? {
            let title: String = r.get(2)?;
            let path = PathBuf::from(r.get::<_, String>(1)?).join(&title);
            let date = DateTime::<Utc>::from_timestamp_nanos(r.get(4)?).with_timezone(&Local);
            rows.push(json!({
                "reference":r.get::<_,i64>(0)?,"title":title,"path":path,
                "size":r.get::<_,u64>(3)?,"modified":date.format("%Y-%m-%d %H:%M:%S").to_string()
            }));
        }
    }
    tx.commit()?;
    Ok(json!({"total":total,"offset":offset,"rows":rows}))
}

pub fn locate(db: &Connection, id: i64) -> Result<PathBuf> {
    Ok(located_file(db, id)?
        .parent()
        .context("原件位置无效")?
        .to_owned())
}

pub(crate) fn located_file(db: &Connection, id: i64) -> Result<PathBuf> {
    writable(db)?;
    let (base, kind, parent, title, size, time): (String, String, String, String, u64, i64) = db
        .query_row(
            "SELECT s.path,s.kind,d.path,i.title,i.size,i.modified_ns FROM inventory_items i
         JOIN inventory_directories d ON i.directory_id=d.id
         JOIN inventory_sources s ON d.source_id=s.id WHERE i.id=?1",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?
        .context("未找到目录索引项")?;
    let dir = Path::new(&parent);
    validate_components(dir)?;
    ensure!(
        Path::new(&base).is_absolute() && dir.is_absolute(),
        "索引路径无效"
    );
    ensure!(
        Path::new(&title).file_name() == Some(OsStr::new(&title))
            && !file_excluded(OsStr::new(&title)),
        "文件名已排除"
    );
    let source = Source::check(db, Path::new(&base))?;
    ensure!(source.kind() == kind, "来源类型已变更");
    let path = dir.join(&title);
    if source.single {
        ensure!(path == source.path, "单文件来源不匹配");
    } else {
        let relative = dir.strip_prefix(&source.path).context("索引项越界")?;
        let mut current = source.path.clone();
        for part in relative.components() {
            ensure!(matches!(part, Component::Normal(_)), "目录名无效");
            current.push(part);
            let meta = fs::symlink_metadata(&current)?;
            ensure!(
                source.accepts(&meta)
                    && meta.is_dir()
                    && !source
                        .private
                        .as_ref()
                        .is_some_and(|p| in_scope(&current, p))
                    && !directory_excluded(&current, &source.path)?
                    && !present(&current.join(MARKER))?,
                "原目录已排除或不可用"
            );
        }
    }
    let trusted = trusted_directory(dir)?;
    ensure!(trusted == dir, "原目录已变更");
    let _guard = platform::guard_directory(&trusted)?;
    let meta = fs::symlink_metadata(&path)?;
    ensure!(
        meta.is_file() && source.accepts(&meta) && meta.len() == size && modified(&meta)? == time,
        "原件元数据已变更，请刷新目录索引"
    );
    Ok(path)
}

pub fn can_excerpt(name: &str, size: u64) -> bool {
    super::scanner::media_type(Path::new(name)) == "text/plain"
        && size <= super::scanner::CONTENT_LIMIT
}

pub fn excerpt(db: &Connection, id: i64) -> Result<String> {
    use std::io::Read;
    let (name, size, stamp): (String, u64, i64) = db.query_row(
        "SELECT title,size,modified_ns FROM inventory_items WHERE id=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    ensure!(can_excerpt(&name, size), "只支持 1 MiB 内的 UTF-8 文本");
    let dir = locate(db, id)?;
    let _guard = platform::guard_directory(&dir)?;
    let path = dir.join(name);
    let file = super::checked_file(&path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.len() == size && modified(&meta)? == stamp,
        "文件已变化"
    );
    let mut body = Vec::new();
    file.take(size + 1).read_to_end(&mut body)?;
    ensure!(
        body.len() as u64 == size && !body.contains(&0) && !super::sensitive(&body),
        "文本不可用"
    );
    ensure!(locate(db, id)? == dir, "原件已变化");
    let text = std::str::from_utf8(&body).context("文件不是 UTF-8")?;
    Ok(text.chars().take(2048).collect())
}

pub fn forget(db: &Connection, id: i64) -> Result<()> {
    writable(db)?;
    ensure!(
        db.execute("DELETE FROM inventory_sources WHERE id=?1", [id])? == 1,
        "未找到目录来源"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
