use super::{
    excluded, immediate, in_scope, modified, normalized, platform, private_area, text,
    trusted_directory, validate_components, writable,
};
use anyhow::{ensure, Context, Result};
use chrono::{DateTime, Local, Utc};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Statement};
use serde_json::{json, Value};
use std::{
    ffi::OsStr,
    fs::{self, File, Metadata, ReadDir},
    io,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const MARKER: &str = ".olympusignore";

fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn unavailable(meta: &Metadata) -> bool {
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

fn file_excluded(name: &OsStr) -> bool {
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
        let mut stmt = db.prepare("SELECT id,path,kind FROM inventory_sources")?;
        let mut rows = stmt.query([])?;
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

struct Folder {
    path: PathBuf,
    _guard: File,
    entries: ReadDir,
    id: Option<i64>,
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

struct Writer<'a> {
    source: i64,
    directories: Statement<'a>,
    items: Statement<'a>,
    totals: Totals,
}

impl Writer<'_> {
    fn directory(&mut self, path: &Path) -> Result<i64> {
        Ok(self.directories.insert(params![self.source, text(path)?])?)
    }

    fn file(&mut self, dir: i64, name: &OsStr, meta: &Metadata, mtime: i64) -> Result<()> {
        self.items.execute(params![
            dir,
            name.to_str().context("文件名无效")?,
            meta.len(),
            mtime
        ])?;
        self.totals.files += 1;
        self.totals.bytes += meta.len();
        Ok(())
    }

    fn walk(&mut self, source: &Source, cancel: &AtomicBool) -> Result<()> {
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
        while let Some(folder) = stack.last_mut() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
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
    writable(db)?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(Totals::default().report(true));
    }
    let source = Source::check(db, path)?;
    let tx = immediate(db)?;
    let id = source.register(&tx)?;
    tx.execute("DELETE FROM inventory_directories WHERE source_id=?1", [id])?;
    let totals = {
        let mut writer=Writer{
            source:id,
            directories:tx.prepare("INSERT INTO inventory_directories(source_id,path) VALUES(?1,?2)")?,
            items:tx.prepare("INSERT INTO inventory_items(directory_id,title,size,modified_ns) VALUES(?1,?2,?3,?4)")?,
            totals:Totals::default(),
        };
        writer.walk(&source, cancel)?;
        writer.totals
    };
    if cancel.load(Ordering::Relaxed) {
        tx.rollback()?;
        return Ok(totals.report(true));
    }
    tx.execute(
        "UPDATE inventory_sources SET files=?1,bytes=?2,excluded=?3,errors=?4,
        updated_at=CURRENT_TIMESTAMP WHERE id=?5",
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
    let (predicate, mut args) = filter(query);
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
    let mut rows = Vec::new();
    if offset < total && limit != 0 {
        args.push((limit.min(1000) as i64).into());
        args.push(i64::try_from(offset)?.into());
        // 先截取页内文件，再为这些行拼接目录。
        let sql = format!(
            "SELECT page.id,page.title,d.path,page.size,page.modified_ns FROM
            (SELECT i.id,i.title,i.directory_id,i.size,i.modified_ns FROM inventory_items i
             {predicate} ORDER BY i.id LIMIT ? OFFSET ?) page
            JOIN inventory_directories d ON d.id=page.directory_id ORDER BY page.id"
        );
        let mut stmt = tx.prepare(&sql)?;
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
    }
    tx.commit()?;
    Ok(json!({"total":total,"offset":offset,"updated_at":updated_at,"rows":rows}))
}

pub(super) fn project_folder(db: &Connection, path: &Path) -> Result<PathBuf> {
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
    // 目录每次刷新都会换行号，定位前重核原件快照。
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

pub fn collection(
    db: &Connection,
    record: &str,
    query: &str,
    offset: usize,
    limit: usize,
) -> Result<Value> {
    writable(db)?;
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
    Ok(trusted)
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
