use super::{immediate, in_scope, text, update, writable, Source};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub fn enabled(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT coalesce((SELECT value='on' FROM settings WHERE key='watch_inventory'),
        EXISTS(SELECT 1 FROM project_inventory))",
        [],
        |r| r.get(0),
    )?)
}

pub fn configure(db: &Connection, on: bool) -> Result<()> {
    writable(db)?;
    db.execute(
        "INSERT OR REPLACE INTO settings(key,value) VALUES('watch_inventory',?)",
        [if on { "on" } else { "off" }],
    )?;
    Ok(())
}

pub fn projects(db: &Connection, path: &Path) -> Result<usize> {
    writable(db)?;
    let source = Source::check(db, path)?;
    ensure!(!source.single, "请选择项目的上级目录");
    db.execute(
        "INSERT OR REPLACE INTO settings VALUES('project_directory',?)",
        [text(&source.path)?],
    )?;
    discover(db)
}

pub fn discover(db: &Connection) -> Result<usize> {
    writable(db)?;
    let Some(parent) = db
        .query_row(
            "SELECT value FROM settings WHERE key='project_directory'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(0);
    };
    let folder = Source::check(db, Path::new(&parent))?;
    ensure!(!folder.single, "项目目录不可用");
    let mut changed = 0;
    for entry in fs::read_dir(&folder.path)?.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_dir() || !folder.accepts(&meta) {
            continue;
        }
        let path = entry.path();
        if db
            .prepare_cached("SELECT 1 FROM project_paths WHERE path=?")?
            .exists([text(&path)?])?
        {
            continue;
        }
        let Ok(child) = Source::check(db, &path) else {
            continue;
        };
        if child.single || child.path.parent() != Some(&folder.path) {
            continue;
        }
        let tx = immediate(db)?;
        if !tx
            .prepare("SELECT 1 FROM settings WHERE key='project_directory' AND value=?")?
            .exists([&parent])?
        {
            break;
        }
        let p = text(&child.path)?;
        if tx
            .prepare("SELECT 1 FROM project_paths WHERE path=?")?
            .exists([p])?
        {
            continue;
        }
        let title = child
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .context("项目名无效")?;
        if title.trim().is_empty() || title.chars().any(char::is_control) {
            continue;
        }
        let id = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO records(id,kind,title) VALUES(?,'project',?)",
            [&id, title],
        )?;
        tx.execute(
            "INSERT INTO project_paths VALUES(?,?,?)",
            params![id, p, child.path.join(".git").is_dir()],
        )?;
        let covered = tx
            .prepare("SELECT path FROM inventory_sources")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .any(|s| {
                let other = Path::new(&s);
                in_scope(&child.path, other) || in_scope(other, &child.path)
            });
        if !covered {
            child.register(&tx)?;
        }
        tx.commit()?;
        changed += 1;
    }
    Ok(changed)
}

#[cfg(windows)]
mod signal {
    use std::{os::windows::ffi::OsStrExt, path::Path};
    use windows_sys::Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
        Storage::FileSystem::{
            FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
            FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
            FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        },
        System::Threading::WaitForSingleObject,
    };
    pub struct Signal(HANDLE);
    impl Signal {
        pub fn open(path: &Path) -> Option<Self> {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            let filter = FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_LAST_WRITE
                | FILE_NOTIFY_CHANGE_SIZE;
            let h = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 1, filter) };
            if h == INVALID_HANDLE_VALUE || h.is_null() {
                None
            } else {
                Some(Self(h))
            }
        }
        pub fn changed(&self) -> bool {
            unsafe {
                if WaitForSingleObject(self.0, 0) != WAIT_OBJECT_0 {
                    return false;
                }
                FindNextChangeNotification(self.0);
            }
            true
        }
    }
    impl Drop for Signal {
        fn drop(&mut self) {
            unsafe {
                FindCloseChangeNotification(self.0);
            }
        }
    }
}

pub(crate) struct Listener {
    path: PathBuf,
    single: bool,
    #[cfg(windows)]
    signal: Option<signal::Signal>,
    stamp: Option<(u64, std::time::SystemTime)>,
}
impl Listener {
    pub(crate) fn open(path: PathBuf, single: bool) -> Self {
        Self {
            #[cfg(windows)]
            signal: if single {
                None
            } else {
                signal::Signal::open(&path)
            },
            path,
            single,
            stamp: None,
        }
    }

    pub(crate) fn changed(&mut self) -> bool {
        if self.single || cfg!(target_os = "linux") {
            let state = fs::symlink_metadata(&self.path)
                .ok()
                .and_then(|m| Some((m.len(), m.modified().ok()?)));
            let before = std::mem::replace(&mut self.stamp, state);
            return self.stamp != before;
        }
        #[cfg(windows)]
        if let Some(w) = &self.signal {
            return w.changed();
        }
        false
    }
}

pub struct Watch {
    stop: Arc<AtomicBool>,
    request: Arc<AtomicBool>,
    pub changed: Arc<AtomicBool>,
    pub scanning: Arc<AtomicBool>,
    handle: Option<JoinHandle<Result<()>>>,
}
impl Watch {
    pub fn start(name: &str, repeat: bool) -> Result<Self> {
        let mut worker = Self {
            stop: Arc::default(),
            request: Arc::default(),
            changed: Arc::default(),
            scanning: Arc::new(AtomicBool::new(true)),
            handle: None,
        };
        let (stop, request, changed, scanning) = (
            worker.stop.clone(),
            worker.request.clone(),
            worker.changed.clone(),
            worker.scanning.clone(),
        );
        let name = name.to_owned();
        worker.handle = Some(
            thread::Builder::new()
                .name("olympus-updates".into())
                .spawn(move || {
                    let db = crate::db::open(&name, false)?;
                    let mut listeners = HashMap::new();
                    let mut full = Instant::now();
                    let mut force = true;
                    let mut next_projects = Instant::now();
                    while !stop.load(Ordering::Relaxed) {
                        if repeat && !enabled(&db)? {
                            break;
                        }
                        let now = Instant::now();
                        force = force || request.swap(false, Ordering::Relaxed) || now >= full;
                        let all=!repeat||crate::workspace::preference(&db,"watch_inventory")?.as_deref()==Some("on");
                        if all&&(force || now >= next_projects) {
                            if discover(&db).unwrap_or(0) > 0 {
                                changed.store(true, Ordering::Release)
                            }
                            next_projects = now + Duration::from_secs(10);
                        }
                        let mut stmt = db.prepare_cached(
                            "SELECT id,path,kind='file' FROM inventory_sources WHERE ? OR id IN (SELECT source_id FROM project_inventory) ORDER BY files,id",
                        )?;
                        let sources = stmt
                            .query_map([all], |r| {
                                Ok((
                                    r.get::<_, i64>(0)?,
                                    PathBuf::from(r.get::<_, String>(1)?),
                                    r.get::<_, bool>(2)?,
                                ))
                            })?
                            .collect::<rusqlite::Result<Vec<_>>>()?;
                        listeners.retain(|id, _| sources.iter().any(|(key, _, _)| id == key));
                        let mut errors = 0;
                        for (id, path, single) in sources {
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            let fresh = !listeners.contains_key(&id);
                            if fresh {
                                if Source::check(&db, &path).is_err() {
                                    errors += 1;
                                    continue;
                                }
                                listeners.insert(id, Listener::open(path.clone(), single));
                            }
                            let listener = listeners.get_mut(&id).unwrap();
                            if !listener.changed() && !force && !fresh {
                                continue;
                            }
                            scanning.store(true, Ordering::Release);
                            let before = db.total_changes();
                            match update(&db, &path, Some(id), &stop) {
                                Ok(result) => {
                                    if result["errors"] != 0 {
                                        errors += 1
                                    }
                                    if db.total_changes() > before + 1 {
                                        changed.store(true, Ordering::Release)
                                    }
                                }
                                Err(_) => {
                                    errors += 1;
                                }
                            }
                        }
                        if force {
                            full = Instant::now()
                                + Duration::from_secs(if cfg!(windows) { 600 } else { 60 });
                            force = false;
                            changed.store(true, Ordering::Release);
                        }
                        scanning.store(false, Ordering::Release);
                        if !repeat {
                            ensure!(errors == 0, "{} 个来源未完全更新", errors);
                            break;
                        }
                        thread::park_timeout(Duration::from_secs(2));
                    }
                    Ok(())
                })?,
        );
        Ok(worker)
    }
    pub fn pending(&self) -> bool {
        self.changed.load(Ordering::Acquire)
            || self.handle.as_ref().is_some_and(|t| t.is_finished())
    }
    pub fn refresh(&self) {
        self.request.store(true, Ordering::Relaxed);
        if let Some(t) = &self.handle {
            t.thread().unpark()
        }
    }
    pub fn finished(&mut self) -> Result<bool> {
        if !self.handle.as_ref().is_some_and(|h| h.is_finished()) {
            return Ok(false);
        }
        self.handle
            .take()
            .unwrap()
            .join()
            .map_err(|_| anyhow::anyhow!("更新线程已停止"))??;
        Ok(true)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}
