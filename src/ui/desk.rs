use super::{
    action::{Command, Input},
    icons,
    paint::{fit, head, offset, skip},
    view::{kind_icon, wrap},
    work::{array, field, App},
    Key, Look,
};
use crate::{db, files::inventory, journal, monitor, prometheus};
use anyhow::{Context, Result};
use ratatui::{
    layout::Rect,
    text::{Line, Span},
    widgets::{Paragraph, Sparkline},
    Frame,
};
use rusqlite::{Connection, InterruptHandle};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Page {
    Processes,
    Git,
    Devices,
    Revisit,
    Yearbook,
    Prometheus,
    Files,
}

pub(super) const PAGES: [Page; 7] = [
    Page::Processes,
    Page::Git,
    Page::Devices,
    Page::Revisit,
    Page::Yearbook,
    Page::Prometheus,
    Page::Files,
];

impl Page {
    pub fn title(self, l: Look) -> &'static str {
        match self {
            Self::Processes => l.t("进程", "Processes"),
            Self::Git => "Git",
            Self::Devices => l.t("设备", "Devices"),
            Self::Revisit => l.t("重访", "Revisit"),
            Self::Yearbook => l.t("年鉴", "Yearbook"),
            Self::Prometheus => l.t("情报", "Prometheus"),
            Self::Files => l.t("文件", "Files"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Processes => icons::MONITOR,
            Self::Git => icons::BRANCH,
            Self::Devices => icons::LAPTOP,
            Self::Revisit => icons::BULB,
            Self::Yearbook => icons::CALENDAR,
            Self::Prometheus => icons::FIRE,
            Self::Files => icons::DIVIDERS,
        }
    }

    fn load(
        self,
        db: &Connection,
        query: &str,
        year: Option<i32>,
        stop: &AtomicBool,
    ) -> Result<Value> {
        match self {
            Self::Git => monitor::approved_repositories(db, stop, None),
            Self::Revisit => journal::revisit(db, query),
            Self::Yearbook => journal::yearbook(db, year),
            Self::Prometheus => prometheus::browse(db, db::snapshot_path(db)?.as_deref(), query),
            Self::Processes | Self::Devices | Self::Files => unreachable!(),
        }
    }
}

const FILE_PAGE: usize = 128;

#[derive(Default)]
struct FileCursor {
    collection: Option<String>,
    recent: bool,
    window: Option<inventory::Since>,
    arrivals: usize,
    merging: bool,
    anchor: Option<String>,
    marked: BTreeMap<i64, i64>,
    can_switch: bool,
    target: usize,
    slot: usize,
    pending: Option<String>,
    interrupt: Arc<Mutex<Option<InterruptHandle>>>,
}

impl FileCursor {
    fn offset(&self) -> usize {
        self.target / FILE_PAGE * FILE_PAGE
    }

    // 尾页行数不足时保留首选行，向前翻页能回到原处。
    fn step(&mut self, key: Key, last: usize) -> bool {
        let base = self.offset();
        let mut keep_slot = false;
        self.target = match key {
            Key::Up | Key::Char('k') => self.target.saturating_sub(1),
            Key::Down | Key::Char('j') => (self.target + 1).min(last),
            Key::Home => 0,
            Key::End => last,
            Key::PageUp if base == 0 => 0,
            Key::PageUp => {
                keep_slot = true;
                base - FILE_PAGE + self.slot
            }
            Key::PageDown if base + FILE_PAGE > last => last,
            Key::PageDown => {
                keep_slot = true;
                (base + FILE_PAGE + self.slot).min(last)
            }
            _ => return false,
        };
        if !keep_slot {
            self.slot = self.target % FILE_PAGE;
        }
        self.offset() != base
    }
}

fn file_page(
    db: &Connection,
    query: &str,
    scope: Option<&str>,
    recent: bool,
    window: Option<&inventory::Since>,
    offset: usize,
    stop: &AtomicBool,
) -> Result<Value> {
    if stop.load(Ordering::Relaxed) {
        return Ok(Value::Null);
    }
    let read = |base| match scope {
        _ if window.is_some() => inventory::changes(db, query, base, FILE_PAGE, window),
        _ if recent => inventory::recent(db, query, base, FILE_PAGE),
        Some(id) => crate::files::inventory::collection(db, id, query, base, FILE_PAGE),
        None => crate::files::inventory::list(db, query, base, FILE_PAGE),
    };
    let data = read(offset)?;
    let total = data["total"].as_u64().unwrap_or_default() as usize;
    if total > 0 && offset >= total && !stop.load(Ordering::Relaxed) {
        return read((total - 1) / FILE_PAGE * FILE_PAGE);
    }
    Ok(data)
}

fn demo_files(db: &Connection, query: &str) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT r.title,l.path,f.size,l.last_seen FROM records r
         JOIN files f ON f.id=r.id JOIN locations l ON l.file_id=f.id
         WHERE r.kind='file' AND r.privacy='demo' AND l.path LIKE 'demo/%'
         AND l.state='available' ORDER BY l.path",
    )?;
    let mut cursor = stmt.query([])?;
    let words = query.to_ascii_lowercase();
    let mut rows = Vec::new();
    let mut updated = String::new();
    while let Some(row) = cursor.next()? {
        let title: String = row.get(0)?;
        let path: String = row.get(1)?;
        let size: i64 = row.get(2)?;
        updated = updated.max(row.get(3)?);
        let label = format!("{title} {path}").to_ascii_lowercase();
        if words.split_whitespace().all(|word| label.contains(word)) {
            rows.push(json!({"title":title,"path":path,"size":size,"modified":"—"}));
        }
    }
    Ok(json!({"total":rows.len(),"rows":rows,"offset":0,"updated_at":updated}))
}

pub(super) struct Desk {
    pub page: Page,
    pub query: String,
    pub pos: usize,
    pub year: Option<i32>,
    data: Value,
    visible: Vec<usize>,
    sampler: monitor::Sampler,
    samples: VecDeque<(u64, u64)>,
    next: Instant,
    demo: bool,
    waiting: Option<JoinHandle<Result<Value>>>,
    stop: Arc<AtomicBool>,
    failure: String,
    files: FileCursor,
    pub controls: Vec<(Rect, Key)>,
    pub cells: Vec<(Rect, usize)>,
    pub table_area: Rect,
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.cancel_read();
    }
}

impl Desk {
    pub fn new(page: Page, demo: bool) -> Self {
        Self {
            page,
            query: String::new(),
            pos: 0,
            year: None,
            data: Value::Null,
            visible: vec![],
            sampler: monitor::Sampler::default(),
            samples: VecDeque::new(),
            next: Instant::now(),
            demo,
            waiting: None,
            stop: Arc::default(),
            failure: String::new(),
            files: FileCursor::default(),
            controls: vec![],
            cells: vec![],
            table_area: Rect::default(),
        }
    }
    pub fn len(&self) -> usize {
        self.visible.len()
    }
    pub fn position(&self) -> (usize, usize) {
        if self.page == Page::Files {
            let total = self.data["total"].as_u64().unwrap_or_default() as usize;
            let offset = self.data["offset"].as_u64().unwrap_or_default() as usize;
            ((offset + self.pos).min(total.saturating_sub(1)), total)
        } else {
            (self.pos, self.len())
        }
    }
    pub fn current(&self) -> Option<&Value> {
        array(&self.data, "rows").get(*self.visible.get(self.pos)?)
    }
    fn file_key(row: &Value) -> Option<i64> {
        row["id"]
            .as_i64()
            .or_else(|| row["reference"].as_i64().map(|n| -n))
    }
    pub fn clear_marks(&mut self) {
        self.files.marked.clear();
    }
    pub fn selected_files(&self, db: &Connection) -> Result<Vec<String>> {
        if self.files.marked.is_empty() {
            return Ok(self
                .inventory_id(db)?
                .map(|id| id.to_string())
                .into_iter()
                .collect());
        }
        Ok(self.files.marked.values().map(i64::to_string).collect())
    }
    pub fn inventory_id(&self, db: &Connection) -> Result<Option<i64>> {
        let Some(row) = self
            .current()
            .filter(|_| !self.demo && self.page == Page::Files && !self.loading())
        else {
            return Ok(None);
        };
        if let Some(reference) = row["reference"].as_i64() {
            return crate::files::inventory::linked_item(db, reference).map(Some);
        }
        Ok(row["id"].as_i64())
    }
    fn live(&self) -> bool {
        self.page == Page::Processes && !self.demo && self.failure.is_empty()
    }
    pub fn polling(&self) -> bool {
        self.live() || self.waiting.is_some()
    }
    pub fn loading(&self) -> bool {
        self.waiting.is_some()
    }

    fn filter(&mut self) {
        let query = self.query.to_lowercase();
        let local = !matches!(self.page, Page::Prometheus | Page::Revisit | Page::Files);
        self.visible = array(&self.data, "rows")
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                if !local || query.is_empty() {
                    return true;
                }
                if self.page == Page::Processes {
                    let name = format!("{} pid {}", field(r, "title").to_lowercase(), r["pid"]);
                    return query.split_whitespace().all(|word| name.contains(word));
                }
                let haystack = format!(
                    "{} {} {}",
                    field(r, "title"),
                    field(r, "summary"),
                    field(r, "path")
                )
                .to_lowercase();
                query.split_whitespace().all(|word| haystack.contains(word))
            })
            .map(|(i, _)| i)
            .collect();
        self.pos = self.pos.min(self.len().saturating_sub(1));
    }

    fn sample(&mut self, mut result: Result<Value>) {
        // 定时采样只更新数值，新进程排在末尾。
        if let Ok(data) = &mut result {
            if let Some(rows) = data["rows"].as_array_mut() {
                let order: HashMap<_, _> = array(&self.data, "rows")
                    .iter()
                    .enumerate()
                    .map(|(i, row)| ((row["pid"].as_u64(), field(row, "title")), i))
                    .collect();
                rows.sort_by_key(|row| {
                    order
                        .get(&(row["pid"].as_u64(), field(row, "title")))
                        .copied()
                        .unwrap_or(usize::MAX)
                });
            }
        }
        self.accept(result);
    }

    pub fn accept(&mut self, result: Result<Value>) {
        let selected = self.current().and_then(|v| v["pid"].as_u64());
        self.failure.clear();
        self.data = match result {
            Ok(data) => data,
            Err(e) => {
                self.failure = e.to_string();
                Value::Null
            }
        };
        self.filter();
        if self.page == Page::Files {
            let offset = self.data["offset"].as_u64().unwrap_or_default() as usize;
            self.pos = self
                .files
                .target
                .saturating_sub(offset)
                .min(self.len().saturating_sub(1));
            if let Some(path) = self.files.anchor.take() {
                if let Some(i) = self
                    .visible
                    .iter()
                    .position(|i| self.data["rows"][*i]["path"] == path)
                {
                    self.pos = i;
                    self.files.slot = i;
                }
            }
            if let Some(w) = &mut self.files.window {
                w.anchor = None;
            }
            self.files.target = self.position().0;
        }
        if let Some(pid) = selected {
            if let Some(index) = self
                .visible
                .iter()
                .position(|i| self.data["rows"][*i]["pid"] == pid)
            {
                self.pos = index;
            }
        }
        if self.live() {
            if let (Some(cpu), Some(mem)) = (
                self.data["cpu_percent"].as_f64(),
                self.data["memory_percent"].as_f64(),
            ) {
                self.samples
                    .push_back(((cpu * 10.).round() as u64, (mem * 10.).round() as u64));
                if self.samples.len() > 240 {
                    self.samples.pop_front();
                }
            }
            self.next = Instant::now() + Duration::from_secs(1);
        }
    }

    fn cancel_read(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(handle) = self.files.interrupt.lock() {
            if let Some(interrupt) = handle.as_ref() {
                interrupt.interrupt();
            }
        }
    }

    fn request_files(&mut self, workspace: String) -> Result<()> {
        // 同时只读一页，快速翻页或更换查询时只保留最新目标。
        if self.loading() {
            self.files.pending = Some(workspace);
            self.cancel_read();
            return Ok(());
        }
        self.failure.clear();
        self.stop = Arc::default();
        let stop = Arc::clone(&self.stop);
        let interrupt = Arc::clone(&self.files.interrupt);
        let query = self.query.clone();
        let offset = self.files.offset();
        let scope = self.files.collection.clone();
        let recent = self.files.recent;
        let window = self.files.window.clone();
        self.waiting = Some(thread::Builder::new().name("olympus-files".into()).spawn(
            move || {
                if stop.load(Ordering::Relaxed) {
                    return Ok(Value::Null);
                }
                let conn = db::open(&workspace, false)?;
                if let Ok(mut slot) = interrupt.lock() {
                    *slot = Some(conn.get_interrupt_handle());
                }
                file_page(
                    &conn,
                    &query,
                    scope.as_deref(),
                    recent,
                    window.as_ref(),
                    offset,
                    &stop,
                )
            },
        )?);
        Ok(())
    }

    pub fn merging(&mut self) -> bool {
        std::mem::take(&mut self.files.merging)
    }
    pub fn arrivals(&mut self, db: &Connection) -> Result<()> {
        if let Some(window) = &self.files.window {
            self.files.arrivals = window.arrivals(db)?;
        }
        Ok(())
    }
    fn mark(&self, db: &Connection) -> Result<()> {
        if let (Some(w), Some(seq)) = (
            &self.files.window,
            self.current().and_then(|r| r["seq"].as_i64()),
        ) {
            w.mark(db, seq)?;
        }
        Ok(())
    }
    pub fn refresh_files(&mut self, db: &Connection, name: &str) -> Result<()> {
        if self.files.window.is_some() {
            return self.arrivals(db);
        }
        if self.files.target > 0 {
            self.files.anchor = self
                .current()
                .and_then(|r| r["path"].as_str().map(str::to_owned));
        }
        self.refresh(db, name)
    }

    fn locate(&self, db: &Connection) -> Result<()> {
        if self.demo || self.page != Page::Files || self.loading() {
            return Ok(());
        }
        if let Some(row) = self.current() {
            let id = if let Some(reference) = row["reference"].as_i64() {
                crate::files::inventory::current_item(db, reference)?
            } else {
                row["id"].as_i64().context("缺少文件编号")?
            };
            crate::files::locate_inventory(db, id)?;
            self.mark(db)?;
        }
        Ok(())
    }

    pub fn refresh(&mut self, db: &Connection, name: &str) -> Result<()> {
        let page = self.page;
        match page {
            Page::Processes => {
                let result = self.sampler.sample(self.demo);
                self.accept(result);
            }
            Page::Devices => self.accept(monitor::devices(self.demo)),
            Page::Files if self.demo => self.accept(demo_files(db, &self.query)),
            Page::Files if db.path().is_none_or(str::is_empty) => {
                self.accept(file_page(
                    db,
                    &self.query,
                    self.files.collection.as_deref(),
                    self.files.recent,
                    self.files.window.as_ref(),
                    self.files.offset(),
                    &self.stop,
                ));
            }
            Page::Files => self.request_files(name.to_owned())?,
            _ if self.demo || db.path().is_none_or(str::is_empty) => {
                self.accept(page.load(db, &self.query, self.year, &self.stop))
            }
            _ => {
                let stop = self.stop.clone();
                let workspace = name.to_owned();
                let query = self.query.clone();
                let year = self.year;
                self.failure.clear();
                self.waiting = Some(thread::Builder::new().name("olympus-view".into()).spawn(
                    move || {
                        let conn = db::open(&workspace, false)?;
                        page.load(&conn, &query, year, &stop)
                    },
                )?);
            }
        }
        Ok(())
    }

    pub fn tick(&mut self) {
        if self.waiting.as_ref().is_some_and(|t| t.is_finished()) {
            let result = self
                .waiting
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("视图读取失败")));
            if let Some(workspace) = self.files.pending.take() {
                if let Err(err) = self.request_files(workspace) {
                    self.accept(Err(err));
                }
            } else {
                self.accept(result);
            }
        } else if self.live() && Instant::now() >= self.next {
            let result = self.sampler.sample(false);
            self.sample(result);
        }
    }

    fn change_year(&mut self, step: isize) {
        let mut years = vec![None];
        years.extend(
            array(&self.data, "years")
                .iter()
                .filter_map(|y| y.as_i64())
                .map(|y| Some(y as i32)),
        );
        let i = years
            .iter()
            .position(|&y| y == self.year)
            .unwrap_or_default();
        self.year = years[(i as isize + step).rem_euclid(years.len() as isize) as usize];
        self.pos = 0;
    }

    pub fn record_id(&self) -> Option<String> {
        let key = match self.page {
            Page::Revisit | Page::Yearbook => "id",
            Page::Git => "project_id",
            _ => return None,
        };
        self.current()?[key].as_str().map(String::from)
    }
}

impl App<'_> {
    pub fn open_desk(&mut self, page: Page) -> Result<()> {
        let mut desk = Desk::new(page, self.demo());
        if page == Page::Files
            && !self.demo()
            && self
                .db
                .prepare("SELECT 1 FROM inventory_refs LIMIT 1")?
                .exists([])?
        {
            desk.files.can_switch = true;
            desk.files.collection = Some(String::new());
        }
        desk.refresh(self.db, self.name)?;
        self.previous_desk = None;
        self.desk = Some(desk);
        Ok(())
    }

    pub fn open_recent(&mut self) -> Result<()> {
        if self.demo() {
            return Ok(());
        }
        let mut desk = Desk::new(Page::Files, false);
        desk.files.recent = true;
        if let Some(w) = &mut self.since {
            if w.end.is_none() {
                w.advance(self.db)?;
            }
            desk.files.window = Some(w.clone());
            desk.arrivals(self.db)?;
        }
        desk.files.can_switch = true;
        desk.refresh(self.db, self.name)?;
        self.previous_desk = None;
        self.desk = Some(desk);
        Ok(())
    }

    pub fn merge_changes(&mut self) -> Result<()> {
        let (Some(w), Some(desk)) = (&mut self.since, &mut self.desk) else {
            return Ok(());
        };
        w.advance(self.db)?;
        let mut window = w.clone();
        window.anchor = desk.current().and_then(|r| r["seq"].as_i64());
        desk.files.anchor = desk
            .current()
            .and_then(|r| r["path"].as_str().map(str::to_owned));
        desk.files.window = Some(window);
        desk.files.arrivals = 0;
        desk.refresh(self.db, self.name)
    }

    pub fn reveal_original(&mut self) -> Result<()> {
        let title = self
            .rows
            .get(self.pos)
            .and_then(|r| r["source_title"].as_str())
            .unwrap_or_default();
        if !title.is_empty() || self.record["originals"] == 1 {
            let page = crate::files::inventory::collection(self.db, self.id(), title, 0, 2)?;
            if page["total"] == 1 {
                if let Some(id) = page["rows"][0]["id"].as_i64() {
                    return crate::files::locate_inventory(self.db, id);
                }
                if let Some(reference) = page["rows"][0]["reference"].as_i64() {
                    let id = crate::files::inventory::current_item(self.db, reference)?;
                    return crate::files::locate_inventory(self.db, id);
                }
            }
        }
        self.originals()
    }

    pub fn originals(&mut self) -> Result<()> {
        if self.demo() || self.record["originals"].as_u64().unwrap_or(0) == 0 {
            return Ok(());
        }
        let mut desk = Desk::new(Page::Files, false);
        desk.files.collection = Some(self.id().to_owned());
        if let Some(title) = self
            .rows
            .get(self.pos)
            .and_then(|r| r["source_title"].as_str())
        {
            desk.query = title.to_owned();
        }
        desk.refresh(self.db, self.name)?;
        self.previous_desk = None;
        self.desk = Some(desk);
        Ok(())
    }

    pub fn desk_search(&mut self, text: String) -> Result<()> {
        let desk = self.desk.as_mut().context("工具已关闭")?;
        desk.query = text;
        desk.pos = 0;
        if matches!(desk.page, Page::Revisit | Page::Prometheus | Page::Files) {
            desk.files.target = 0;
            desk.files.slot = 0;
            desk.data = Value::Null;
            desk.visible.clear();
            desk.refresh(self.db, self.name)?;
        } else {
            desk.filter();
        }
        Ok(())
    }

    pub fn desk_key(&mut self, key: Key) -> Result<bool> {
        let desk = self.desk.as_mut().unwrap();
        let page = desk.page;
        let i = PAGES.iter().position(|p| *p == page).unwrap_or_default();
        let last = desk.len().saturating_sub(1);
        match key {
            Key::F(3) => self.look.next_theme(),
            Key::Esc if !desk.query.is_empty() => self.desk_search(String::new())?,
            Key::F(4) | Key::Esc => self.desk = None,
            Key::F(6) if desk.files.recent => self.desk = None,
            Key::F(6) if !desk.demo => self.open_recent()?,
            Key::F(5) if page == Page::Files && !desk.files.recent => self.desk = None,
            Key::F(5) => self.open_desk(Page::Files)?,
            Key::Char('q') => return Ok(true),
            Key::Left | Key::BackTab | Key::Char('h') => {
                self.open_desk(PAGES[(i + PAGES.len() - 1) % PAGES.len()])?
            }
            Key::Right | Key::Tab | Key::Char('l') => {
                self.open_desk(PAGES[(i + 1) % PAGES.len()])?
            }
            Key::Char('m') if page == Page::Files && !desk.demo => {
                if let (Some(key), Some(id)) = (
                    desk.current().and_then(Desk::file_key),
                    desk.inventory_id(self.db)?,
                ) {
                    if desk.files.marked.remove(&key).is_none() {
                        anyhow::ensure!(desk.files.marked.len() < 25, "每次至多选择 25 项");
                        desk.files.marked.insert(key, id);
                    }
                }
            }
            Key::Char('a') if page == Page::Files && desk.files.can_switch => {
                desk.clear_marks();
                if desk.files.window.take().is_some() {
                    desk.files.arrivals = 0;
                    desk.files.merging = false;
                } else if desk.files.recent {
                    desk.files.recent = false;
                    desk.files.collection = None;
                    desk.files.can_switch = self
                        .db
                        .prepare("SELECT 1 FROM inventory_refs LIMIT 1")?
                        .exists([])?;
                } else {
                    desk.files.collection = desk.files.collection.is_none().then(String::new);
                }
                desk.pos = 0;
                desk.files.target = 0;
                desk.files.slot = 0;
                desk.data = Value::Null;
                desk.visible.clear();
                desk.refresh(self.db, self.name)?;
            }
            Key::Char('7') if page == Page::Files => {}
            Key::Char(c @ '1'..='7') => self.open_desk(PAGES[c as usize - '1' as usize])?,
            Key::Up
            | Key::Down
            | Key::Char('j' | 'k')
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
                if page == Page::Files =>
            {
                let total = desk.position().1;
                if total > 0 {
                    if desk.files.step(key, total - 1) {
                        desk.refresh(self.db, self.name)?;
                    } else if !desk.loading() {
                        desk.pos = desk.files.target % FILE_PAGE;
                    }
                }
            }
            Key::Up | Key::Char('k') => desk.pos = desk.pos.saturating_sub(1),
            Key::Down | Key::Char('j') => desk.pos = (desk.pos + 1).min(last),
            Key::Home => desk.pos = 0,
            Key::End => desk.pos = last,
            Key::PageUp => desk.pos = desk.pos.saturating_sub(10),
            Key::PageDown => desk.pos = (desk.pos + 10).min(last),
            Key::Char('r') if desk.files.window.is_some() => {
                desk.files.merging = self.db.path().is_some_and(|p| !p.is_empty());
                self.merge_changes()?;
                self.sync_files()?;
            }
            Key::Char('r') if page == Page::Files && !desk.demo => self.sync_files()?,
            Key::Char('r') if !desk.loading() => desk.refresh(self.db, self.name)?,
            Key::Char(c @ ('[' | ']')) if page == Page::Yearbook && !desk.loading() => {
                desk.change_year(if c == '[' { -1 } else { 1 });
                desk.refresh(self.db, self.name)?;
            }
            Key::Char('/') => self.prompt(Input::DeskSearch),
            Key::Char('g') if page == Page::Files && !desk.demo => {
                self.command(Command::Handoff)?
            }
            Key::Char('p') if page == Page::Prometheus && !desk.demo => {
                self.command(Command::Snapshot)?
            }
            Key::Char('x') => self.command(Command::Cancel)?,
            Key::Char('?') => self.command(Command::Keys)?,
            Key::Char('o') if page == Page::Files && !desk.demo && !desk.loading() => {
                desk.locate(self.db)?;
            }
            Key::Char('o') if desk.record_id().is_some() => {
                let id = desk.record_id().unwrap();
                self.previous_desk = self.desk.take();
                self.go(&id)?;
                self.focus = super::work::Focus::Detail;
            }
            Key::Enter if desk.len() > 0 && !desk.loading() => {
                desk.mark(self.db)?;
                let lines = desk.detail_lines(self.look);
                let title = field(desk.current().unwrap(), "title").to_owned();
                self.sheet(&title, lines, None, None);
                if page == Page::Files && !self.demo() {
                    if let super::Overlay::Sheet(s) = &mut self.overlay {
                        s.locate = true;
                    }
                }
            }
            _ => {}
        }
        Ok(false)
    }
}

fn columns(rect: Rect, left: u16) -> (Rect, Rect) {
    let width = left.min(rect.width);
    (
        Rect { width, ..rect },
        Rect::new(rect.x + width, rect.y, rect.width - width, rect.height),
    )
}

fn padded(body: &str, width: u16) -> String {
    let s = fit(body, width);
    format!(
        "{}{}",
        s,
        " ".repeat(usize::from(width).saturating_sub(s.width()))
    )
}

fn percent(value: &Value) -> String {
    value
        .as_f64()
        .map_or_else(|| "—".into(), |v| format!("{v:.1}%"))
}

fn bytes(value: &Value) -> String {
    match value.as_u64() {
        Some(v) if v >= 1073741824 => format!("{:.1} GiB", v as f64 / 1073741824.0),
        Some(v) => format!("{:.1} MiB", v as f64 / 1048576.0),
        _ => "—".into(),
    }
}

fn file_size(value: &Value) -> String {
    match value.as_u64() {
        Some(v) if v < 1024 => format!("{v} B"),
        Some(v) if v < 1048576 => format!("{:.1} KiB", v as f64 / 1024.0),
        Some(v) if v >= 1099511627776 => format!("{:.1} TiB", v as f64 / 1099511627776.0),
        _ => bytes(value),
    }
}

fn file_icon(name: &str) -> &'static str {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "bmp" | "jpg" | "jpeg" | "gif" | "webp" | "tif" | "tiff" | "svg" | "heic" => {
            icons::PICTURE
        }
        "md" | "txt" | "rst" | "org" => icons::NOTE,
        "pdf" | "epub" | "djvu" => icons::BOOKS,
        "doc" | "docx" | "odt" | "rtf" | "tex" => icons::SCROLL,
        "csv" | "tsv" | "xls" | "xlsx" | "ods" => icons::DIVIDERS,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" => icons::CABINET,
        "rs" | "py" | "jl" | "c" | "cpp" | "h" | "hpp" | "js" | "ts" | "go" | "java" | "ps1"
        | "sh" => icons::LAPTOP,
        _ => icons::PAGE,
    }
}

fn file_metadata(row: &Value, l: Look) -> [String; 2] {
    let mut size = file_size(&row["size"]);
    if let Some(n) = row["size"].as_u64().filter(|n| *n >= 1024) {
        size.push_str(&format!("  ({n} B)"));
    }
    [
        format!("{}  {size}", l.t("大小", "Size")),
        format!(
            "{}  {}",
            l.t("修改时间", "Modified"),
            field(row, "modified")
        ),
    ]
}

impl Desk {
    fn source(&self, l: Look) -> &str {
        match self.page {
            Page::Files if self.demo => l.t("演示附件", "Demo files"),
            Page::Files => l.t("本地文件索引", "Local file index"),
            _ => field(&self.data, "source"),
        }
    }

    fn timestamp(&self) -> String {
        let raw = field(&self.data, "updated_at");
        chrono::DateTime::parse_from_rfc3339(raw)
            .map(|d| {
                d.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string()
            })
            .unwrap_or_else(|_| raw.to_owned())
    }
    fn title(&self, l: Look) -> String {
        let mut title = match self.files.collection.as_deref() {
            _ if self.files.window.is_some() => l.t("自上次以来", "Since last visit"),
            _ if self.files.recent => l.t("最近更新", "Recent"),
            Some("") => l.t("精选文件", "Selected files"),
            Some(id) if id.starts_with("draft:") => l.t("待核实", "Pending"),
            Some(_) => l.t("原件", "Originals"),
            None => self.page.title(l),
        }
        .to_owned();
        if self.files.arrivals > 0 {
            title.push_str(&format!(
                "    {} {}",
                l.t("另有", "More"),
                self.files.arrivals
            ));
        }
        if !self.files.marked.is_empty() {
            title.push_str(&format!(
                "  {} {}",
                l.t("已选", "Selected"),
                self.files.marked.len()
            ));
        }
        if let Some(year) = self.year {
            title.push_str(&format!(
                "  {}",
                if year == 0 {
                    l.t("日期未知", "Unknown").into()
                } else {
                    year.to_string()
                }
            ));
        }
        if !self.query.is_empty() {
            title.push_str(&format!("  / {}", self.query));
        }
        title
    }

    fn detail_lines(&self, l: Look) -> Vec<String> {
        let mut lines: Vec<String> = self
            .current()
            .map(|row| {
                array(row, "detail")
                    .iter()
                    .filter_map(|line| line.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if self.page == Page::Files {
            if let Some(row) = self.current() {
                lines.extend(file_metadata(row, l));
                lines.extend([
                    String::new(),
                    l.t("完整路径", "Full path").to_owned(),
                    field(row, "path").to_owned(),
                ]);
            }
        }
        if !self.source(l).is_empty() {
            lines.extend([
                String::new(),
                format!("{}  {}", l.t("来源", "Source"), self.source(l)),
                self.timestamp(),
            ]);
        }
        lines
    }

    fn sidebar(&mut self, f: &mut Frame, area: Rect, l: Look) {
        let h = if area.height >= 16 { 11 } else { area.height };
        let nav = l.box_in(f, head(area, h), l.t("F4  工具", "F4  Tools"), false);
        let selected = PAGES
            .iter()
            .position(|p| *p == self.page)
            .unwrap_or_default();
        let start = offset(selected, PAGES.len(), nav.height as usize);
        for (i, page) in PAGES
            .iter()
            .enumerate()
            .skip(start)
            .take(nav.height as usize)
        {
            let y = (i - start) as u16
                + if nav.height >= 9 {
                    1 + u16::from(i >= 3)
                } else {
                    0
                };
            let active = self.page == *page;
            let marker = if active { "▌" } else { " " };
            let style = if active { l.gold() } else { l.panel() };
            let row = Line::from(vec![
                Span::styled(
                    format!(" {marker}{} ", i + 1),
                    if active { l.gold() } else { l.soft() },
                ),
                Span::styled(page.icon(), style),
                Span::styled(format!(" {}", page.title(l)), style),
            ]);
            let target = head(skip(nav, y), 1);
            self.controls
                .push((target, Key::Char((b'1' + i as u8) as char)));
            f.render_widget(Paragraph::new(row), target);
        }
        if area.height <= h {
            return;
        }
        let area = skip(area, h);
        let inner = l.box_in(
            f,
            area,
            if self.page == Page::Yearbook {
                l.t("年份", "Years")
            } else {
                l.t("来源", "Source")
            },
            false,
        );
        if self.page == Page::Yearbook {
            let groups = array(&self.data, "groups");
            let largest = groups
                .iter()
                .filter_map(|g| g["records"].as_u64())
                .max()
                .unwrap_or(1)
                .max(1);
            let chosen = groups
                .iter()
                .position(|g| g["year"].as_i64() == self.year.map(i64::from))
                .unwrap_or_default();
            let begin = offset(chosen, groups.len(), inner.height as usize);
            for (row, g) in groups
                .iter()
                .skip(begin)
                .take(inner.height as usize)
                .enumerate()
            {
                let y = g["year"].as_i64().unwrap_or_default();
                let label = if y == 0 {
                    "  — ".into()
                } else {
                    format!("{y:04}")
                };
                let n = g["records"].as_u64().unwrap_or_default();
                let w = inner.width.saturating_sub(8 + n.to_string().len() as u16) as u64;
                let filled = (w * n).div_ceil(largest) as usize;
                let style = if self.year.map(i64::from) == Some(y) {
                    l.gold()
                } else {
                    l.ice()
                };
                let spans = vec![
                    Span::styled(format!(" {label} "), style),
                    Span::styled("━".repeat(filled), style),
                    Span::styled("─".repeat(w as usize - filled), l.rule()),
                    Span::styled(format!(" {n}"), l.panel()),
                ];
                f.render_widget(
                    Paragraph::new(Line::from(spans)),
                    head(skip(inner, row as u16), 1),
                );
            }
        } else {
            let source = match self.page {
                Page::Revisit if !self.data.is_null() => l.t("档案与关联", "Records & links"),
                _ => self.source(l),
            };
            let mut row = 0;
            for line in wrap(source, inner.width.saturating_sub(2)) {
                l.text(f, inner, row, &format!(" {line}"), l.ice());
                row += 1;
            }
            for line in self.timestamp().split_whitespace() {
                l.text(f, inner, row + 1, &format!(" {line}"), l.soft());
                row += 1;
            }
        }
    }

    fn gauge(&self, f: &mut Frame, area: Rect, l: Look, cpu: bool) {
        let title = if cpu { "CPU" } else { "RAM" };
        let v = &self.data[if cpu { "cpu_percent" } else { "memory_percent" }];
        let style = if cpu { l.gold() } else { l.ice() };
        let inner = l.box_in(f, area, title, false);
        let headline = if cpu {
            format!(
                " {}    {} {}",
                percent(v),
                self.data["process_count"],
                l.t("进程", "processes")
            )
        } else {
            format!(
                " {}    {} / {}",
                percent(v),
                bytes(&self.data["memory_used_bytes"]),
                bytes(&self.data["memory_total_bytes"])
            )
        };
        l.text(f, inner, 0, &headline, style);
        if inner.width < 4 || inner.height < 2 {
            return;
        }
        let width = inner.width - 2;
        let n = (f64::from(width) * v.as_f64().unwrap_or_default() / 100.)
            .round()
            .clamp(0., f64::from(width)) as usize;
        let scale = Line::from(vec![
            Span::raw(" "),
            Span::styled("━".repeat(n), style),
            Span::styled("─".repeat(width as usize - n), l.rule()),
        ]);
        f.render_widget(Paragraph::new(scale), head(skip(inner, 1), 1));
        if self.samples.len() > 1 && inner.height > 2 {
            let data: Vec<u64> = self
                .samples
                .iter()
                .rev()
                .take(width as usize)
                .map(|v| if cpu { v.0 } else { v.1 })
                .collect();
            let spark = Sparkline::default()
                .data(&data)
                .style(style)
                .max(1000)
                .direction(ratatui::widgets::RenderDirection::RightToLeft);
            f.render_widget(
                spark,
                Rect::new(inner.x + 1, inner.y + 2, width, inner.height - 2),
            );
        }
    }

    fn table(&mut self, f: &mut Frame, area: Rect, l: Look) {
        self.table_area = area;
        let inner = l.box_in(f, area, &self.title(l), true);
        if self.len() == 0 {
            let label = if self.loading() {
                l.t("读取中", "Loading")
            } else if !self.failure.is_empty() {
                &self.failure
            } else if !self.query.is_empty() {
                l.t("无匹配", "No matches")
            } else {
                match self.page {
                    Page::Git => l.t("暂无已登记的仓库", "No registered repositories"),
                    Page::Yearbook => l.t("尚无事件", "No events"),
                    Page::Revisit => l.t("暂无搁置的实验", "No paused experiments"),
                    Page::Prometheus => l.t("尚无匹配的导师", "No matching profiles"),
                    Page::Files if self.files.window.is_some() => l.t("没有新变化", "No changes"),
                    Page::Files => l.t("尚无索引文件", "No indexed files"),
                    _ => l.t("暂无数据", "No data"),
                }
            };
            if self.files.window.is_some() && !self.timestamp().is_empty() {
                l.text(f, inner, 2, &format!(" {}", self.timestamp()), l.soft());
            }
            for (i, line) in wrap(label, inner.width.saturating_sub(2))
                .into_iter()
                .enumerate()
            {
                l.text(
                    f,
                    inner,
                    i as u16,
                    &format!(" {line}"),
                    if self.failure.is_empty() {
                        l.soft()
                    } else {
                        l.warn()
                    },
                );
            }
            return;
        }
        let proc = self.page == Page::Processes;
        let (col1, col2) = match self.page {
            Page::Processes => (l.t("名称", "Name"), ""),
            Page::Git => (l.t("项目", "Project"), l.t("分支", "Branch")),
            Page::Devices => (l.t("名称", "Name"), l.t("概况", "Summary")),
            Page::Revisit => (l.t("档案", "Record"), l.t("状态", "Status")),
            Page::Yearbook => (l.t("档案", "Record"), l.t("事件", "Event")),
            Page::Prometheus => (l.t("导师", "Researcher"), l.t("院校", "University")),
            Page::Files => (l.t("文件名", "Name"), l.t("大小", "Size")),
        };
        let pid = proc && inner.width >= 47;
        let visible = inner.width.saturating_sub(3);
        let file_width = match visible {
            54.. => 33,
            42.. => 24,
            22.. => 12,
            _ => 0,
        };
        let file_fields = |size: &str, modified: &str| match file_width {
            0 => String::new(),
            12 => format!("  {size}"),
            _ => {
                let date = if file_width == 24 {
                    modified.get(..10).unwrap_or(modified)
                } else {
                    modified
                };
                format!("  {}  {date}", padded(size, 10))
            }
        };
        let left = if proc {
            visible.saturating_sub(if pid { 31 } else { 21 }).max(6)
        } else if self.page == Page::Files {
            visible.saturating_sub(file_width)
        } else {
            (visible * 3 / 5).max(6)
        };
        let process_fields = |a: &str, b: &str, c: &str| {
            if pid {
                format!(" {a:>8}  {b:>7}  {c:>10}")
            } else {
                format!(" {b:>7}  {c:>10}")
            }
        };
        let right = if proc {
            process_fields("PID", "CPU", "RAM")
        } else if self.page == Page::Files {
            file_fields(col2, l.t("修改时间", "Modified"))
        } else {
            format!("  {col2}")
        };
        l.text(
            f,
            inner,
            0,
            &format!(
                "  {}{right}",
                padded(&format!("{}{col1}", if proc { "" } else { "   " }), left)
            ),
            l.ice(),
        );
        let rows = skip(inner, 1);
        let start = offset(self.pos, self.len(), rows.height as usize);
        for (i, index) in self
            .visible
            .iter()
            .skip(start)
            .take(rows.height as usize)
            .enumerate()
        {
            let row = &self.data["rows"][*index];
            let active = i + start == self.pos;
            let base = if active { l.selected() } else { l.panel() };
            let highlight = if active { l.gold() } else { l.ice() };
            let marked = self.page == Page::Files
                && Self::file_key(row).is_some_and(|id| self.files.marked.contains_key(&id));
            let marker = if marked {
                "+ "
            } else if active {
                "▸ "
            } else {
                "  "
            };
            let icon = match self.page {
                Page::Git => icons::FOLDER,
                Page::Revisit | Page::Yearbook => kind_icon(field(row, "kind")),
                Page::Devices => {
                    if row["kind"] == "cpu" {
                        icons::LAPTOP
                    } else if row["kind"] == "disk" {
                        icons::CABINET
                    } else {
                        icons::GEAR
                    }
                }
                Page::Prometheus => icons::MICROSCOPE,
                Page::Files => file_icon(field(row, "title")),
                Page::Processes => "",
            };
            let title = field(row, "title");
            let text = if proc {
                title.to_owned()
            } else {
                format!("{icon} {title}")
            };
            let info = if proc {
                process_fields(
                    &row["pid"].to_string(),
                    &percent(&row["cpu_percent"]),
                    &bytes(&row["memory_bytes"]),
                )
            } else if self.page == Page::Files {
                file_fields(&file_size(&row["size"]), field(row, "modified"))
            } else {
                format!("  {}", field(row, "summary"))
            };
            let line = Line::from(vec![
                Span::styled(marker, if active { l.cursor() } else { base }),
                Span::styled(padded(&text, left), base),
                Span::styled(
                    fit(&info, visible.saturating_sub(left)),
                    if active {
                        base
                    } else if proc {
                        highlight
                    } else {
                        l.soft()
                    },
                ),
            ]);
            let target = head(skip(rows, i as u16), 1);
            self.cells.push((target, i + start));
            f.render_widget(Paragraph::new(line).style(base), target);
        }
    }

    fn sections(&self, row: &Value, l: Look, width: u16) -> Vec<(String, ratatui::style::Style)> {
        let mut out = vec![];
        let head = |title: &str| {
            (
                format!(
                    "\n{}  {}",
                    title,
                    "─".repeat(usize::from(width).saturating_sub(title.width() + 2))
                ),
                l.ice(),
            )
        };
        let entry = |v: &Value, key: &str| (field(v, key).to_owned(), l.panel());
        let subtle = |s: &str| (s.to_owned(), l.soft());
        match self.page {
            Page::Files => {
                let [size, modified] = file_metadata(row, l);
                out.push((size, l.panel()));
                out.push(subtle(&modified));
                if !field(row, "subject").is_empty() {
                    out.push(entry(row, "subject"));
                    if !field(row, "locator").is_empty() {
                        out.push(subtle(field(row, "locator")));
                    }
                }
                match field(row, "change") {
                    "added" => out.push((l.t("新增", "New").into(), l.gold())),
                    "modified" => out.push((l.t("修改", "Modified").into(), l.gold())),
                    _ => {}
                }
                out.push(head(l.t("完整路径", "Full path")));
                out.push(entry(row, "path"));
            }
            Page::Revisit => {
                if !field(row, "record_summary").is_empty() {
                    out.push(entry(row, "record_summary"));
                }
                let ideas = array(row, "ideas");
                if !ideas.is_empty() {
                    out.push(head(l.t("设想", "Idea")));
                    for idea in ideas {
                        out.push(entry(idea, "title"));
                        if !field(idea, "summary").is_empty() {
                            out.push(subtle(field(idea, "summary")));
                        }
                    }
                }
                let mut evidence = array(row, "observations")
                    .iter()
                    .chain(array(row, "equipment"))
                    .chain(array(row, "reasons"))
                    .peekable();
                if evidence.peek().is_some() {
                    out.push(head(l.t("证据", "Evidence")));
                    for item in evidence {
                        let review = if item["conflict"] == 1 {
                            l.t("冲突", "Conflict")
                        } else {
                            super::view::show_field(l, item, "review_state")
                        };
                        let label = super::view::show_field(l, item, "field");
                        out.push((format!("{label}  {}", field(item, "value")), l.panel()));
                        out.push(subtle(&format!("  {review}  {}", field(item, "locator"))));
                    }
                }
                let platforms = array(row, "platforms");
                if !platforms.is_empty() {
                    out.push(head(l.t("平台", "Platform")));
                    for p in platforms {
                        out.push((
                            format!("{}  {}", icons::FOLDER, field(p, "title")),
                            l.gold(),
                        ));
                        if !field(p, "summary").is_empty() {
                            out.push(entry(p, "summary"));
                        }
                    }
                }
                if !array(row, "gaps").is_empty() {
                    out.push(head(l.t("待核", "Review")));
                    for gap in array(row, "gaps") {
                        out.push((gap.as_str().unwrap_or_default().into(), l.warn()));
                    }
                }
            }
            Page::Yearbook => {
                for item in array(row, "detail") {
                    let text = item.as_str().unwrap_or_default();
                    if text.starts_with("事件  ") || text.starts_with("时间  ") {
                        continue;
                    }
                    if text.starts_with("来源  ") || text.starts_with("出处  ") {
                        out.push(subtle(text));
                    } else {
                        out.push((text.to_owned(), l.panel()));
                    }
                }
                if let Some(group) = array(&self.data, "groups")
                    .iter()
                    .find(|g| g["year"] == row["year"])
                {
                    out.push(head(field(group, "label")));
                    if let Some(counts) = group["by_kind"].as_object() {
                        for (kind, count) in counts {
                            out.push((
                                format!(
                                    "{} {}  {count}",
                                    kind_icon(kind),
                                    super::view::label(l, kind)
                                ),
                                l.panel(),
                            ));
                        }
                    }
                    out.push(head(l.t("纪事", "Chronicle")));
                    for r in array(&self.data, "rows")
                        .iter()
                        .filter(|r| r["year"] == row["year"])
                        .take(16)
                    {
                        let event = field(r, "summary");
                        let title = field(r, "title");
                        out.push((
                            format!("{event}  {title}"),
                            if row["id"] == r["id"] {
                                l.gold()
                            } else {
                                l.panel()
                            },
                        ));
                    }
                }
            }
            Page::Prometheus => {
                out.push((
                    format!("{}  {}", field(row, "school"), field(row, "department")),
                    l.panel(),
                ));
                let topics = array(row, "topics");
                if !topics.is_empty() {
                    out.push(head(l.t("方向", "Topics")));
                    for t in topics {
                        out.push((t.as_str().unwrap_or_default().to_owned(), l.panel()));
                    }
                }
                if !array(row, "admissions").is_empty() {
                    out.push(head(l.t("招生", "Admissions")));
                    for ad in array(row, "admissions") {
                        let year = ad["entry_year"]
                            .as_i64()
                            .map_or_else(|| "—".into(), |y| y.to_string());
                        let kind = match field(ad, "scope") {
                            "cohort" => l.t("名单", "List"),
                            "directory" => l.t("目录", "Directory"),
                            _ => l.t("院系公告", "Department notice"),
                        };
                        out.push((format!("{year}  {kind}  {}", field(ad, "name")), l.panel()));
                    }
                }
                if !array(row, "evidence").is_empty() {
                    out.push(head(l.t("证据", "Evidence")));
                    for e in array(row, "evidence") {
                        out.push(entry(e, "title"));
                        if !field(e, "url").is_empty() {
                            out.push(subtle(field(e, "url")));
                        }
                    }
                }
            }
            _ => {
                for value in array(row, "detail") {
                    out.push((value.as_str().unwrap_or_default().to_owned(), l.panel()));
                }
            }
        }
        out
    }

    fn preview(&self, f: &mut Frame, area: Rect, l: Look) {
        let Some(row) = self.current() else { return };
        let inner = l.box_in(f, area, l.t("详情", "Details"), false);
        let width = inner.width.saturating_sub(2);
        let mut i = 0;
        let mut lines = vec![(field(row, "title").to_owned(), l.gold())];
        lines.extend(self.sections(row, l, width));
        for (text, style) in lines {
            for line in wrap(&text, width) {
                if i >= inner.height {
                    return;
                }
                l.text(f, inner, i, &format!(" {line}"), style);
                i += 1;
            }
        }
    }

    pub fn choose_row(&mut self, index: usize) {
        if index < self.len() && !self.loading() {
            self.pos = index;
            if self.page == Page::Files {
                self.files.target = self.position().0;
            }
        }
    }

    pub fn draw(&mut self, f: &mut Frame, area: Rect, l: Look) {
        self.controls.clear();
        self.cells.clear();
        let mut main = area;
        if area.width >= 80 {
            let (nav, content) = columns(area, if l.en { 23 } else { 20 });
            self.sidebar(f, nav, l);
            main = content;
        }
        if self.page == Page::Processes
            && main.height >= 12
            && main.width >= 48
            && !self.data.is_null()
        {
            let h = if self.demo || main.height < 18 { 4 } else { 8 };
            let (cpu, memory) = columns(head(main, h), main.width / 2);
            self.gauge(f, cpu, l, true);
            self.gauge(f, memory, l, false);
            main = skip(main, h);
        }
        if self.page != Page::Processes && area.width >= 120 && self.current().is_some() {
            let (list, preview) = columns(main, main.width * 11 / 20);
            self.table(f, list, l);
            self.preview(f, preview, l);
        } else {
            self.table(f, main, l);
        }
    }

    pub fn footer(&self, f: &mut Frame, area: Rect, l: Look) {
        let mut hints = vec![("←→", l.t("切换", "Switch")), ("/", l.t("搜索", "Search"))];
        if self.page == Page::Yearbook {
            hints.push(("[]", l.t("年份", "Year")));
        }
        if !self.demo && self.page == Page::Prometheus {
            hints.push(("p", l.t("快照", "Snapshot")));
        }
        if self.current().is_some() {
            hints.push(("Enter", l.t("详情", "Details")));
        }
        if self.record_id().is_some() {
            hints.push(("o", l.t("档案", "Record")));
        }
        if self.page == Page::Files {
            if !self.demo && self.current().is_some() && !self.loading() {
                hints.push(("o", l.t("定位", "Locate")));
            }
            if self.files.can_switch {
                hints.push((
                    "a",
                    if self.files.window.is_some() {
                        l.t("历史", "History")
                    } else if self.files.recent || self.files.collection.is_some() {
                        l.t("全部", "All")
                    } else {
                        l.t("精选", "Selected")
                    },
                ));
            }
            if !self.demo {
                hints.push(("F6", l.t("最近", "Recent")));
                hints.push(("m", l.t("标记", "Mark")));
                hints.push(("g", l.t("交接", "MCP")));
            }
            if self.position().1 > FILE_PAGE {
                hints.push(("Pg↑↓", l.t("翻页", "Page")));
            }
        }
        hints.push(("Esc", l.t("返回", "Back")));
        if self.live() {
            hints.push(("r", l.t("重排", "Rank")));
        } else {
            hints.push(("r", l.t("刷新", "Refresh")));
        }
        hints.extend([("F3", l.t("主题", "Theme")), ("q", l.t("退出", "Quit"))]);
        l.bar(f, area, 0, &hints);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_processes_keep_order_selection_and_filter_until_ranked() {
        let frame = |pids: &[u32]| {
            let rows: Vec<_> = pids.iter().enumerate().map(|(rank, pid)| {
                json!({"pid":pid,"title":"worker","cpu_percent":90-rank,"summary":"125 MiB"})
            }).collect();
            Ok(json!({"rows":rows}))
        };
        let mut desk = Desk::new(Page::Processes, false);
        desk.accept(frame(&[11, 22, 33]));
        desk.pos = 1;
        desk.sample(frame(&[22, 44, 33, 11]));
        assert_eq!(desk.pos, 1);
        assert_eq!(desk.current().unwrap()["pid"], 22);
        assert_eq!(desk.current().unwrap()["cpu_percent"], 90);
        assert_eq!(desk.data["rows"][3]["pid"], 44);
        desk.sample(frame(&[33, 44, 22]));
        assert_eq!(desk.pos, 0);
        assert_eq!(desk.current().unwrap()["pid"], 22);
        desk.accept(frame(&[33, 44, 22]));
        assert_eq!(desk.pos, 2);
        desk.query = "WORKER 22".into();
        desk.filter();
        desk.sample(frame(&[33, 22]));
        assert_eq!(desk.len(), 1);
        assert_eq!(desk.current().unwrap()["pid"], 22);
        desk.query = "125".into();
        desk.filter();
        assert_eq!(desk.len(), 0);
        desk.query.clear();
        desk.sample(frame(&[]));
        assert!(desk.current().is_none());
    }

    fn indexed() -> Result<Connection> {
        let db = Connection::open_in_memory()?;
        db::migrate(&db)?;
        db.execute_batch(
            "INSERT INTO inventory_sources(id,path,files) VALUES(1,'/fixture',257);
             INSERT INTO inventory_directories(id,source_id,path) VALUES(1,1,'/fixture');
             WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<257)
             INSERT INTO inventory_items(id,directory_id,title,size,modified_ns)
             SELECT n,1,printf('样本%03d.txt',n),n*1024,1700000000000000000 FROM seq;",
        )?;
        Ok(db)
    }

    #[test]
    fn file_types_use_existing_icons() {
        assert_eq!(file_icon("图纸.JpG"), icons::PICTURE);
        assert_eq!(file_icon("2026.星桥.pdf"), icons::BOOKS);
        assert_eq!(file_icon("notes.txt"), icons::NOTE);
        assert_eq!(file_icon("扫描.tif.exe"), icons::PAGE);
        assert_eq!(file_icon("README"), icons::PAGE);
    }

    #[test]
    fn files_navigate_across_pages_and_filter_all_rows() -> Result<()> {
        let db = indexed()?;
        db.pragma_update(None, "query_only", true)?;
        let mut app = App::new(&db, "scratch", Look::new(true, false))?;
        app.open_desk(Page::Yearbook)?;
        app.desk_key(Key::Char('7'))?;
        let desk = app.desk.as_ref().unwrap();
        assert_eq!(desk.len(), 128);
        assert_eq!(desk.position(), (0, 257));
        for (key, expected) in [
            (Key::Down, 1),
            (Key::PageDown, 129),
            (Key::PageDown, 256),
            (Key::PageUp, 129),
            (Key::Char('r'), 129),
            (Key::Home, 0),
            (Key::End, 256),
            (Key::Up, 255),
            (Key::Char('j'), 256),
            (Key::Home, 0),
        ] {
            app.desk_key(key)?;
            let desk = app.desk.as_ref().unwrap();
            assert_eq!(desk.position(), (expected, 257));
            assert_eq!(desk.current().unwrap()["id"], expected + 1);
            assert!(desk.len() <= FILE_PAGE);
        }
        app.desk_search("样本257 TXT".into())?;
        let desk = app.desk.as_ref().unwrap();
        assert_eq!(desk.position(), (0, 1));
        let row = desk.current().unwrap();
        assert_eq!(row["title"], "样本257.txt");
        let details = desk.detail_lines(app.look);
        assert!(details.iter().any(|s| s == field(row, "path")));
        assert!(details.iter().any(|s| s.contains("263168 B")));
        assert!(details.iter().any(|s| s.contains(field(row, "modified"))));
        app.desk_search("不存在的材料".into())?;
        assert_eq!(app.desk.as_ref().unwrap().position(), (0, 0));
        app.desk_key(Key::Esc)?;
        assert_eq!(app.desk.as_ref().unwrap().position(), (0, 257));
        app.desk_key(Key::F(5))?;
        assert!(app.desk.is_none());
        Ok(())
    }

    #[test]
    fn since_stays_fixed_and_merges_around_the_selected_file() -> Result<()> {
        let db = indexed()?;
        db.execute_batch("INSERT INTO settings VALUES('mode','local');
           INSERT INTO inventory_recent(item_id,change) VALUES(1,'baseline'),(2,'added'),(3,'modified')")?;
        let mut app = App::prepare(&db, "scratch", Look::new(true, false), false)?;
        app.open_recent()?;
        assert_eq!(app.desk.as_ref().unwrap().position(), (0, 2));
        app.desk_key(Key::Enter)?;
        app.overlay = super::super::Overlay::None;
        db.execute_batch("INSERT INTO inventory_recent(item_id,change) SELECT id,'added' FROM inventory_items WHERE id>3")?;
        let d = app.desk.as_mut().unwrap();
        d.refresh_files(&db, "scratch")?;
        assert_eq!(d.position(), (0, 2));
        assert_eq!(d.files.arrivals, 254);
        assert_eq!(d.current().unwrap()["id"], 3);
        app.desk_key(Key::Char('r'))?;
        let d = app.desk.as_ref().unwrap();
        assert_eq!(d.current().unwrap()["id"], 3);
        assert_eq!(d.position(), (254, 256));
        let mut fresh = App::prepare(&db, "scratch", Look::new(true, false), false)?;
        fresh.open_recent()?;
        assert_eq!(fresh.desk.as_ref().unwrap().position(), (0, 255));
        fresh.desk_search("样本003".into())?;
        assert_eq!(fresh.desk.as_ref().unwrap().position(), (0, 0));
        fresh.desk_key(Key::Char('a'))?;
        assert_eq!(fresh.desk.as_ref().unwrap().position(), (0, 1));
        Ok(())
    }

    #[test]
    fn marked_files_share_one_preview_and_default_to_cancel() -> Result<()> {
        let db = indexed()?;
        db.execute("INSERT INTO settings VALUES('mode','local')", [])?;
        let mut app = App::new(&db, "scratch", Look::new(true, false))?;
        app.open_desk(Page::Files)?;
        for key in [
            Key::Char('m'),
            Key::PageDown,
            Key::Char('m'),
            Key::Char('g'),
        ] {
            app.desk_key(key)?;
        }
        let enter = || {
            crossterm::event::Event::Key(crossterm::event::KeyEvent::new(
                Key::Enter,
                crossterm::event::KeyModifiers::NONE,
            ))
        };
        app.overlay_event(enter())?;
        let crate::ui::Overlay::Sheet(sheet) = &app.overlay else {
            panic!("未显示申请")
        };
        assert!(!sheet.yes);
        assert!(sheet.lines.iter().any(|l| l.contains("样本001.txt")));
        assert!(sheet.lines.iter().any(|l| l.contains("样本129.txt")));
        app.overlay_event(enter())?;
        assert!(crate::harness::queue(&db)?.is_empty());
        Ok(())
    }

    #[test]
    fn file_list_starts_curated_and_can_return_to_all() -> Result<()> {
        let db = indexed()?;
        let mut app = App::new(&db, "scratch", Look::new(true, false))?;
        assert!(app.desk.is_none());
        db.execute_batch("INSERT INTO records(id,kind,title) VALUES('s','study','主题');")?;
        crate::files::inventory::link(&db, "s", 257)?;
        app.refresh("")?;
        app.open_desk(Page::Files)?;
        let desk = app.desk.as_ref().unwrap();
        assert_eq!(desk.position(), (0, 1));
        assert_eq!(desk.inventory_id(&db)?, Some(257));
        app.desk_key(Key::Char('a'))?;
        assert_eq!(app.desk.as_ref().unwrap().position(), (0, 257));
        app.desk_key(Key::Char('a'))?;
        assert_eq!(app.desk.as_ref().unwrap().position(), (0, 1));
        app.desk_key(Key::Esc)?;
        app.originals()?;
        assert_eq!(app.desk.as_ref().unwrap().position(), (0, 1));
        assert!(!app.desk.as_ref().unwrap().files.can_switch);
        Ok(())
    }

    #[test]
    fn demo_files_are_separate_and_never_located() -> Result<()> {
        let db = indexed()?;
        db.execute_batch(
            "INSERT INTO settings(key,value) VALUES('mode','demo');
             INSERT INTO records(id,kind,title,privacy) VALUES('f','file','001.bmp','demo');
             INSERT INTO roots(id,path,state) VALUES('r','demo','ready');
             INSERT INTO files(id,content_hash,size,media_type) VALUES('f','hash',42,'image/bmp');
             INSERT INTO locations(file_id,path,root_id) VALUES('f','demo/001.bmp','r');",
        )?;
        db.pragma_update(None, "query_only", true)?;
        let mut app = App::new(&db, "demo", Look::new(true, false))?;
        app.open_desk(Page::Yearbook)?;
        app.desk_key(Key::F(5))?;
        let desk = app.desk.as_ref().unwrap();
        assert_eq!(desk.position(), (0, 1));
        assert_eq!(desk.current().unwrap()["path"], "demo/001.bmp");
        assert!(!desk.polling());
        app.desk_key(Key::Char('o'))?;
        assert!(app.desk.is_some());
        app.desk_search("样本".into())?;
        assert_eq!(app.desk.as_ref().unwrap().position(), (0, 0));
        app.desk_key(Key::F(4))?;
        assert!(app.desk.is_none());
        Ok(())
    }

    #[test]
    fn repeated_file_requests_cancel_the_reader_and_keep_one_target() -> Result<()> {
        let mut desk = Desk::new(Page::Files, false);
        let stop = Arc::clone(&desk.stop);
        desk.waiting = Some(thread::spawn(|| Ok(Value::Null)));
        desk.request_files("scratch".into())?;
        desk.query = "样本".into();
        desk.request_files("scratch".into())?;
        assert!(stop.load(Ordering::Relaxed));
        assert_eq!(desk.files.pending.as_deref(), Some("scratch"));
        desk.waiting.take().unwrap().join().unwrap()?;
        Ok(())
    }
}
