use super::*;
use files::inventory::watch::Listener;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub struct Background {
    stop: Arc<AtomicBool>,
    pub processed: Arc<AtomicUsize>,
    pub scanning: Arc<AtomicBool>,
    job: Option<JoinHandle<Result<()>>>,
}
impl Drop for Background {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(job) = self.job.take() {
            job.thread().unpark();
            let _ = job.join();
        }
    }
}
impl Background {
    pub fn start(db: &Connection, name: &str) -> Result<Option<Self>> {
        if db::is_demo(db)
            || db.path().is_none_or(str::is_empty)
            || !db
                .prepare("SELECT 1 FROM review_sources LIMIT 1")?
                .exists([])?
        {
            return Ok(None);
        }
        let mut task = Self {
            stop: Arc::default(),
            processed: Arc::default(),
            scanning: Arc::default(),
            job: None,
        };
        let (stop, processed, scanning) = (
            task.stop.clone(),
            task.processed.clone(),
            task.scanning.clone(),
        );
        let key = name.to_owned();
        task.job = Some(
            thread::Builder::new()
                .name("olympus-sources".into())
                .spawn(move || {
                    let db = db::open(&key, false)?;
                    let mut listeners = HashMap::new();
                    let mut next = Instant::now();
                    while !stop.load(Ordering::Relaxed) {
                        let roots = evidence_scope(&db)?
                            .into_iter()
                            .filter(|s| s["enabled"] == 1)
                            .collect::<Vec<_>>();
                        if roots.is_empty() {
                            return Ok(());
                        }
                        let full = Instant::now() >= next;
                        if full {
                            next = Instant::now() + Duration::from_secs(120)
                        }
                        listeners.retain(|key, _| roots.iter().any(|r| r["id"] == *key));
                        for root in roots {
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            let id = field(&root, "id");
                            let path = std::path::PathBuf::from(field(&root, "path"));
                            let fresh = !listeners.contains_key(id);
                            if !files::valid_watched_root(&db, &path) {
                                continue;
                            }
                            let watch = listeners
                                .entry(id.to_owned())
                                .or_insert_with(|| Listener::open(path, false));
                            let changed = watch.changed();
                            if !fresh && !full && !changed {
                                continue;
                            }
                            scanning.store(true, Ordering::Release);
                            processed.store(0, Ordering::Relaxed);
                            let result = files::scan_observed(
                                &db,
                                &stop,
                                |n| processed.store(n, Ordering::Relaxed),
                                Some(id),
                            );
                            scanning.store(false, Ordering::Release);
                            if result.is_err()
                                && !stop.load(Ordering::Relaxed)
                                && db
                                    .prepare("SELECT 1 FROM review_sources WHERE root_id=?")?
                                    .exists([id])?
                            {
                                result?;
                            }
                        }
                        thread::park_timeout(Duration::from_secs(2));
                    }
                    Ok(())
                })?,
        );
        Ok(Some(task))
    }
    pub fn check(&mut self) -> Result<bool> {
        if self.job.as_ref().is_some_and(JoinHandle::is_finished) {
            self.job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("目录观察已停止")))?;
            return Ok(true);
        }
        Ok(self.job.is_none())
    }
}
