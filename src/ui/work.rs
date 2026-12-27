use super::{ctrl, icons, key, Command, Key, Look, Overlay};
use crate::{catalog, db, files};
use anyhow::{anyhow, ensure, Result};
use crossterm::event::Event;
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
};

pub(super) fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
pub(super) fn array<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map_or(&[], Vec::as_slice)
}

#[derive(Copy, Clone, PartialEq)]
pub(super) enum Focus {
    Nav,
    Results,
    Detail,
}

#[derive(Copy, Clone, PartialEq)]
pub(super) enum Lens {
    Tree,
    Museum,
    Timeline,
    Graph,
}

impl Lens {
    fn key(self) -> &'static str {
        match self {
            Self::Tree => "tree",
            Self::Museum => "museum",
            Self::Timeline => "timeline",
            Self::Graph => "graph",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Tree => Self::Museum,
            Self::Museum => Self::Timeline,
            Self::Timeline => Self::Graph,
            Self::Graph => Self::Tree,
        }
    }

    pub fn label(self, l: Look) -> &'static str {
        match self {
            Self::Tree => l.t("文件树", "Files"),
            Self::Museum => l.t("展厅", "Gallery"),
            Self::Timeline => l.t("时间线", "Timeline"),
            Self::Graph => l.t("关系图", "Graph"),
        }
    }
}

#[derive(Copy, Clone, PartialEq)]
pub(super) enum Section {
    Home,
    Highlights,
    Projects,
    Research,
    Library,
    Museum,
    Palace,
    Timeline,
    Recent,
    Tools,
    Archived,
    Settings,
}

pub(super) const SECTIONS: [Section; 10] = [
    Section::Home,
    Section::Projects,
    Section::Research,
    Section::Library,
    Section::Museum,
    Section::Palace,
    Section::Timeline,
    Section::Tools,
    Section::Archived,
    Section::Settings,
];

impl Section {
    pub fn icon(self) -> &'static str {
        match self {
            Self::Home => icons::HOME,
            Self::Highlights => icons::COMPASS,
            Self::Projects => icons::FOLDER,
            Self::Research => icons::MICROSCOPE,
            Self::Library => icons::BOOKS,
            Self::Museum => icons::TEMPLE,
            Self::Palace => icons::BRAIN,
            Self::Timeline => icons::CLOCK,
            Self::Recent => icons::CALENDAR,
            Self::Tools => icons::MONITOR,
            Self::Archived => icons::CABINET,
            Self::Settings => icons::GEAR,
        }
    }

    pub fn label(self, l: Look) -> &'static str {
        match self {
            Self::Home => l.t("总览", "Overview"),
            Self::Highlights => l.t("专栏", "Collection"),
            Self::Projects => l.t("全部项目", "Projects"),
            Self::Research => l.t("科研", "Research"),
            Self::Library => l.t("图书馆", "Library"),
            Self::Museum => l.t("博物馆", "Museum"),
            Self::Palace => l.t("思想宫殿", "Mind palace"),
            Self::Timeline => l.t("时间线", "Timeline"),
            Self::Recent => l.t("最近更新", "Recent"),
            Self::Tools => l.t("监控", "Monitor"),
            Self::Archived => l.t("归档", "Archive"),
            Self::Settings => l.t("设置", "Settings"),
        }
    }
    fn includes(self, r: &Value) -> bool {
        let kind = field(r, "kind");
        match self {
            Self::Projects => kind == "project",
            Self::Research => matches!(kind, "paper" | "study" | "experiment" | "discovery"),
            Self::Library => matches!(kind, "book" | "reading" | "note" | "paper" | "file"),
            Self::Museum => matches!(kind, "award" | "exhibit" | "achievement" | "experience"),
            Self::Palace => matches!(kind, "idea" | "map" | "discovery"),
            Self::Timeline => kind != "plan" && (kind != "file" || !r["event_id"].is_null()),
            Self::Archived => field(r, "status") == "archived",
            _ => true,
        }
    }
}

pub(super) enum Task {
    Register(String),
    Root(String),
    Scope,
    Scan,
}

pub(super) struct Job {
    task: Task,
    handle: JoinHandle<Result<Value>>,
    pub stop: Arc<AtomicBool>,
    pub count: Arc<AtomicUsize>,
}

impl Job {
    pub fn label(&self, l: Look) -> String {
        let mode = if self.stop.load(Ordering::Relaxed) {
            l.t("取消中", "Stopping")
        } else if matches!(self.task, Task::Scan) {
            l.t("索引中", "Indexing")
        } else {
            l.t("估算中", "Estimating")
        };
        format!("{mode} {}", self.count.load(Ordering::Relaxed))
    }
}

pub(super) struct App<'a> {
    pub db: &'a Connection,
    pub name: &'a str,
    pub look: Look,
    pub section: Section,
    pub sections: Vec<Section>,
    pub featured: Option<(String, String, String)>,
    pub nav: usize,
    pub focus: Focus,
    pub lens: Lens,
    pub rows: Vec<Value>,
    pub pos: usize,
    pub record: Value,
    pub scroll: u16,
    pub query: String,
    pub overlay: Overlay,
    pub message: String,
    pub since: Option<files::inventory::Since>,
    classic: bool,
    pub popup: super::view::Popup,
    pub watch: Option<files::inventory::watch::Watch>,
    pub job: Option<Job>,
    pub worker: Option<super::assist::Worker>,
    pub desk: Option<super::desk::Desk>,
    pub previous_desk: Option<super::desk::Desk>,
    pub provider: String,
    pub roots: Vec<(String, String)>,
    pub kinds: Vec<(String, usize)>,
    history: Vec<String>,
    return_to: Option<(Lens, String)>,
}

impl Drop for App<'_> {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.close();
        }
        if let Some(job) = self.job.take() {
            job.stop.store(true, Ordering::Relaxed);
            let _ = job.handle.join();
        }
    }
}

impl<'a> App<'a> {
    pub fn new(db: &'a Connection, name: &'a str, look: Look) -> Result<Self> {
        Self::prepare(db, name, look, true)
    }
    pub fn prepare(db: &'a Connection, name: &'a str, look: Look, eager: bool) -> Result<Self> {
        let mut app = Self {
            db,
            name,
            look,
            section: Section::Home,
            sections: SECTIONS.to_vec(),
            featured: None,
            nav: 0,
            focus: Focus::Results,
            lens: Lens::Tree,
            rows: vec![],
            pos: 0,
            record: Value::Null,
            scroll: 0,
            query: String::new(),
            overlay: Overlay::None,
            message: String::new(),
            since: (!eager && name != "demo").then(files::inventory::Since::begin),
            classic: eager,
            popup: super::view::Popup::new(eager),
            watch: None,
            job: None,
            worker: None,
            desk: None,
            previous_desk: None,
            provider: String::new(),
            roots: vec![],
            kinds: vec![],
            history: vec![],
            return_to: None,
        };
        if !app.demo() {
            if db
                .prepare("SELECT 1 FROM inventory_sources LIMIT 1")?
                .exists([])?
            {
                app.sections.insert(7, Section::Recent);
            }
            if files::inventory::watch::enabled(db)? && db.path().is_some_and(|p| !p.is_empty()) {
                app.watch = Some(files::inventory::watch::Watch::start(name, true)?);
            }
            app.featured = db
                .query_row(
                    "SELECT h.record_id,h.caption,r.title FROM highlights h
                 JOIN records r ON r.id=h.record_id WHERE h.position=0",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            if app.featured.is_some() {
                app.sections.insert(1, Section::Highlights);
            }
        }
        if !eager {
            return Ok(app);
        }
        app.stats()?;
        app.refresh("")?;
        if app.demo() {
            if let Some(i) = app.rows.iter().position(|r| r["kind"] == "award") {
                app.select(i)?;
            }
        }
        Ok(app)
    }

    pub fn demo(&self) -> bool {
        self.name == "demo"
    }
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.worker.is_some()
    }
    pub fn id(&self) -> &str {
        field(&self.record, "id")
    }
    pub fn section_name(&self, section: Section) -> &str {
        if let (Section::Highlights, Some((_, label, title))) = (section, &self.featured) {
            self.look.t(label, title)
        } else {
            section.label(self.look)
        }
    }

    pub fn shelf(&self) -> bool {
        !self.demo()
            && match self.section {
                Section::Home => self.featured.is_some() && self.lens == Lens::Tree,
                Section::Highlights
                | Section::Projects
                | Section::Research
                | Section::Museum
                | Section::Library
                | Section::Palace => self.lens == Lens::Museum,
                _ => false,
            }
    }

    pub fn stats(&mut self) -> Result<()> {
        self.kinds = self
            .db
            .prepare(
                "SELECT kind,count(*) AS n FROM records
            WHERE id NOT IN (SELECT record_id FROM highlights WHERE position>0)
            GROUP BY kind ORDER BY n DESC,kind",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut stmt = self.db.prepare("SELECT id,path FROM roots ORDER BY path")?;
        self.roots = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(())
    }

    pub fn refresh(&mut self, keep: &str) -> Result<()> {
        let mut center = keep.to_owned();
        if self.lens == Lens::Graph && center.is_empty() {
            let hits = catalog::search(self.db, &self.query)?;
            let matched = hits
                .as_array()
                .and_then(|a| a.iter().find(|r| self.section.includes(r)));
            if let Some(first) = matched {
                center = field(first, "id").to_owned();
            } else {
                self.rows.clear();
                return self.select(0);
            }
        }
        let result = if self.shelf() {
            catalog::shelf(self.db, &self.query)?
        } else {
            catalog::view(
                self.db,
                self.lens.key(),
                &self.query,
                (!center.is_empty()).then_some(center.as_str()),
            )?
        };
        self.rows = match result {
            Value::Array(rows) => rows,
            _ => vec![],
        };
        if self.shelf()
            && matches!(
                self.section,
                Section::Home
                    | Section::Research
                    | Section::Library
                    | Section::Museum
                    | Section::Palace
            )
        {
            let groups = catalog::drafts::groups(self.db, &self.query)?;
            if self.section == Section::Home && self.query.is_empty() {
                self.rows.extend(groups.into_iter().take(6));
            } else {
                self.rows.extend(groups);
            }
        }
        if self.lens != Lens::Graph {
            let shelf = self.shelf();
            let section = self.section;
            if self.featured.is_some()
                && !shelf
                && matches!(
                    section,
                    Section::Highlights | Section::Projects | Section::Timeline
                )
            {
                let mut stmt = self
                    .db
                    .prepare("SELECT record_id FROM highlights WHERE position>0")?;
                let children = stmt
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
                self.rows.retain(|r| {
                    let child = children.contains(field(r, "id"));
                    match section {
                        Section::Highlights => {
                            child
                                || self
                                    .featured
                                    .as_ref()
                                    .is_some_and(|(id, _, _)| id == field(r, "id"))
                        }
                        Section::Timeline => !child || !r["event_id"].is_null(),
                        _ => !child,
                    }
                });
            }
            self.rows.retain(|r| {
                if shelf {
                    if section == Section::Highlights {
                        return !r["position"].is_null();
                    }
                    if r["position"].as_i64().is_some_and(|p| p > 0) || r["status"] == "archived" {
                        return false;
                    }
                    if section == Section::Home && r["kind"] == "file" {
                        return false;
                    }
                }
                section.includes(r)
            });
        }
        let pos = self
            .rows
            .iter()
            .position(|r| field(r, "id") == keep)
            .unwrap_or(0);
        self.select(pos)?;
        if !keep.is_empty() && self.id() != keep {
            self.message = self
                .look
                .t(
                    "此视图或筛选无匹配项，按 Esc 返回。",
                    "Outside this filter. Esc to return.",
                )
                .into();
        }
        Ok(())
    }

    fn select(&mut self, pos: usize) -> Result<()> {
        self.pos = pos.min(self.rows.len().saturating_sub(1));
        self.scroll = 0;
        self.record = if let Some(row) = self.rows.get(self.pos) {
            if row["suggestion"] == 1 {
                catalog::drafts::detail(self.db, row)?
            } else {
                catalog::get_record(self.db, field(row, "id"))?
            }
        } else {
            if self.focus == Focus::Detail {
                self.focus = Focus::Results;
            }
            Value::Null
        };
        Ok(())
    }

    pub fn navigate(&mut self, section: Section) -> Result<()> {
        if section == Section::Recent {
            return self.open_recent();
        }
        if section == Section::Tools {
            return self.open_desk(super::desk::Page::Processes);
        }
        self.previous_desk = None;
        self.section = section;
        self.nav = self
            .sections
            .iter()
            .position(|s| *s == section)
            .unwrap_or(0);
        self.query.clear();
        self.focus = Focus::Results;
        self.lens = match section {
            Section::Home => Lens::Tree,
            Section::Library if self.demo() => Lens::Tree,
            Section::Timeline => Lens::Timeline,
            Section::Palace if self.demo() => Lens::Graph,
            _ => Lens::Museum,
        };
        self.history.clear();
        self.return_to = None;
        if section == Section::Settings {
            self.pos = 0;
            self.scroll = 0;
            self.record = Value::Null;
            self.rows.clear();
            return Ok(());
        }
        self.refresh("")
    }

    pub fn search(&mut self, q: String) -> Result<()> {
        let previous = std::mem::replace(&mut self.query, q);
        self.focus = Focus::Results;
        if self.section == Section::Settings {
            self.section = Section::Home;
            self.nav = 0;
        }
        if let Err(e) = self.refresh("") {
            self.query = previous;
            return Err(e);
        }
        self.history.clear();
        self.return_to = None;
        Ok(())
    }

    pub fn go(&mut self, id: &str) -> Result<()> {
        if self.section == Section::Settings {
            self.section = Section::Home;
            self.nav = 0;
        }
        let previous = self
            .rows
            .first()
            .map(|row| field(row, "id").to_owned())
            .unwrap_or_default();
        if self.lens == Lens::Graph && !previous.is_empty() && previous != id {
            self.history.push(previous);
        }
        self.lens = Lens::Graph;
        self.focus = Focus::Results;
        self.refresh(id)
    }

    pub fn start(&mut self, task: Task) -> Result<()> {
        ensure!(
            !self.demo(),
            "{}",
            self.look.t("演示库只读。", "Demo is read-only.")
        );
        ensure!(
            !self.busy(),
            "{}",
            self.look
                .t("已有任务在执行。", "A task is already running.")
        );
        let name = self.name.to_owned();
        let roots = match &task {
            Task::Root(s) | Task::Register(s) => vec![s.clone()],
            Task::Scan | Task::Scope => {
                ensure!(
                    !self.roots.is_empty(),
                    "{}",
                    self.look.t(
                        "请先按 r 登记项目或在设置中添加索引目录。",
                        "Press r to register a project or add a root in Settings."
                    )
                );
                self.roots.iter().map(|(_, s)| s.clone()).collect()
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let count = Arc::new(AtomicUsize::new(0));
        let cancel = stop.clone();
        let progress = count.clone();
        let scan = matches!(task, Task::Scan);
        let existing_roots = matches!(task, Task::Scope);
        let handle = thread::Builder::new()
            .name("olympus-index".into())
            .spawn(move || {
                let conn = db::open(&name, false)?;
                if scan {
                    return files::scan(&conn, &cancel, |n| progress.store(n, Ordering::Relaxed));
                }
                let mut scopes = Vec::new();
                for path in &roots {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let preview = match files::preview_root_cancel(&conn, Path::new(path), &cancel)
                    {
                        Ok(p) => p,
                        Err(_) if existing_roots => {
                            serde_json::json!({"path":path,"unavailable":true})
                        }
                        Err(e) => return Err(e),
                    };
                    progress.fetch_add(
                        preview["files"].as_u64().unwrap_or_default() as usize,
                        Ordering::Relaxed,
                    );
                    scopes.push(preview);
                }
                Ok(Value::Array(scopes))
            })?;
        self.job = Some(Job {
            task,
            handle,
            stop,
            count,
        });
        Ok(())
    }

    pub fn sync_files(&mut self) -> Result<()> {
        if self.demo() {
            return Ok(());
        }
        if self.db.path().is_none_or(str::is_empty) {
            if let Some(desk) = &mut self.desk {
                desk.refresh(self.db, self.name)?;
            }
        } else if let Some(w) = &self.watch {
            w.refresh();
        } else {
            self.watch = Some(files::inventory::watch::Watch::start(
                self.name,
                files::inventory::watch::enabled(self.db)?,
            )?);
        }
        Ok(())
    }

    fn poll_files(&mut self) -> Result<()> {
        let Some(w) = &mut self.watch else {
            return Ok(());
        };
        if !matches!(self.overlay, Overlay::None) || self.desk.as_ref().is_some_and(|d| d.loading())
        {
            return Ok(());
        }
        let finished = w.finished();
        let changed = w.changed.swap(false, Ordering::Acquire);
        if !matches!(finished, Ok(false)) {
            self.watch = None;
        }
        if changed {
            if self.desk.as_mut().is_some_and(|d| d.merging()) {
                self.merge_changes()?;
            } else if let Some(desk) = &mut self.desk {
                if desk.page == super::desk::Page::Files {
                    desk.refresh_files(self.db, self.name)?;
                }
            }
            if self.classic && self.section != Section::Settings && self.lens != Lens::Graph {
                let selected = self.id().to_owned();
                self.stats()?;
                self.refresh(&selected)?;
            }
        }
        finished?;
        Ok(())
    }

    pub fn tick(&mut self) -> Result<()> {
        self.poll_files()?;
        if let Some(desk) = &mut self.desk {
            desk.tick();
        }
        self.finish_worker()?;
        if !matches!(self.overlay, Overlay::None)
            || !self.job.as_ref().is_some_and(|j| j.handle.is_finished())
        {
            return Ok(());
        }
        let Some(job) = self.job.take() else {
            return Ok(());
        };
        let result = job
            .handle
            .join()
            .map_err(|_| anyhow!("Index worker stopped"))??;
        let l = self.look;
        if matches!(job.task, Task::Scan) {
            let label = if result["cancelled"].as_bool() == Some(true) {
                l.t("已取消", "Cancelled")
            } else {
                l.t("已完成", "Done")
            };
            self.message = if result["errors"] == 0 {
                label.into()
            } else {
                format!("{}  {}", l.t("扫描异常", "Issues"), result["errors"])
            };
            if self.classic {
                self.stats()?;
                if self.section != Section::Settings {
                    let selected = self.id().to_owned();
                    self.refresh(&selected)?;
                }
            }
        } else if job.stop.load(Ordering::Relaxed) {
            self.message = l.t("已取消预览。", "Preview cancelled.").into();
        } else {
            self.scope(job.task, &result);
        }
        Ok(())
    }

    fn switch_focus(&mut self, reverse: bool) {
        self.focus = match (self.focus, reverse) {
            (Focus::Results, false) | (Focus::Nav, true) if !self.record.is_null() => Focus::Detail,
            (Focus::Results, _) | (Focus::Detail, false) => Focus::Nav,
            _ => Focus::Results,
        };
    }

    fn move_by(&mut self, step: isize) -> Result<()> {
        match self.focus {
            Focus::Nav => {
                self.nav = self
                    .nav
                    .saturating_add_signed(step)
                    .min(self.sections.len() - 1)
            }
            Focus::Results if self.section == Section::Settings => {
                self.pos = self
                    .pos
                    .saturating_add_signed(step)
                    .min(self.settings().len().saturating_sub(1));
            }
            Focus::Results => self.select(self.pos.saturating_add_signed(step))?,
            Focus::Detail => self.scroll = self.scroll.saturating_add_signed(step as i16),
        }
        Ok(())
    }

    fn enter(&mut self) -> Result<()> {
        match self.focus {
            Focus::Nav => self.navigate(self.sections[self.nav]),
            Focus::Results if self.section == Section::Settings => {
                if let Some((_, action)) = self.settings().into_iter().nth(self.pos) {
                    self.command(action)?;
                }
                Ok(())
            }
            Focus::Results
                if matches!(self.section, Section::Home | Section::Projects)
                    && self
                        .featured
                        .as_ref()
                        .is_some_and(|(id, _, _)| id == self.id()) =>
            {
                self.navigate(Section::Highlights)
            }
            Focus::Results if self.lens == Lens::Graph && self.pos != 0 => {
                let selected = self.id().to_owned();
                self.go(&selected)
            }
            Focus::Results => {
                if !self.record.is_null() {
                    self.focus = Focus::Detail;
                }
                Ok(())
            }
            Focus::Detail => self.command(Command::Related),
        }
    }

    fn back(&mut self) -> Result<()> {
        if self.previous_desk.is_some() {
            self.desk = self.previous_desk.take();
            return Ok(());
        }
        if self.focus != Focus::Results {
            self.focus = Focus::Results;
        } else if let Some((lens, id)) = self.return_to.take() {
            self.lens = lens;
            self.refresh(&id)?;
        } else if let Some(previous) = self.history.pop() {
            self.refresh(&previous)?;
        } else if !self.query.is_empty() {
            self.search(String::new())?;
        } else if self.section != Section::Home {
            self.navigate(Section::Home)?;
        } else {
            self.focus = Focus::Nav;
        }
        Ok(())
    }

    pub fn handle(&mut self, event: Event) -> Result<bool> {
        if !matches!(self.overlay, Overlay::None) {
            self.overlay_event(event)?;
            return Ok(false);
        }
        let Some(code) = key(&event) else {
            return Ok(false);
        };
        self.message.clear();
        if ctrl(&event, 'p') {
            self.desk = None;
            self.command(Command::Palette)?;
            return Ok(false);
        }
        if self.desk.is_some() {
            return self.desk_key(code);
        }
        match code {
            Key::F(4) => self.open_desk(super::desk::Page::Processes)?,
            Key::F(5) => self.open_desk(super::desk::Page::Files)?,
            Key::F(6) if !self.demo() => self.open_recent()?,
            Key::Char('f') => self.originals()?,
            Key::Char('g') if !self.demo() => self.command(Command::Handoff)?,
            Key::Char('I') if !self.demo() => self.command(Command::Model)?,
            Key::Char('c') if !self.demo() => self.command(Command::Ocr)?,
            Key::Char('v') => self.command(Command::Text(false))?,
            Key::Char('1') => self.focus = Focus::Nav,
            Key::Char('2') => self.focus = Focus::Results,
            Key::Char('3') if !self.record.is_null() => self.focus = Focus::Detail,
            Key::Char('q') => return Ok(true),
            Key::Esc => self.back()?,
            Key::Up | Key::Char('k') => self.move_by(-1)?,
            Key::Down | Key::Char('j') => self.move_by(1)?,
            Key::PageUp => self.move_by(-10)?,
            Key::PageDown => self.move_by(10)?,
            Key::Home => self.move_by(-32767)?,
            Key::End => self.move_by(32767)?,
            Key::Tab => self.switch_focus(false),
            Key::BackTab => self.switch_focus(true),
            Key::Left => {
                if self.focus == Focus::Detail {
                    self.focus = Focus::Results;
                } else {
                    self.focus = Focus::Nav;
                }
            }
            Key::Right if self.focus == Focus::Results && !self.record.is_null() => {
                self.focus = Focus::Detail
            }
            Key::Right | Key::Enter => self.enter()?,
            Key::F(3) => self.look.next_theme(),
            Key::F(2) if self.section != Section::Settings => {
                let id = self.id().to_owned();
                let old_lens = self.lens;
                self.lens = self.lens.next();
                self.history.clear();
                self.focus = Focus::Results;
                self.refresh(&id)?;
                self.return_to = (!id.is_empty() && self.id() != id).then_some((old_lens, id));
            }
            Key::Char('/') => self.command(Command::Search)?,
            Key::Char('?') => self.command(Command::Help)?,
            Key::Char('r') => self.command(Command::Register)?,
            Key::Char('s') => self.command(Command::Scan)?,
            Key::Char('x') => self.command(Command::Cancel)?,
            Key::Char('n') => self.command(Command::New)?,
            Key::Char('e') => self.command(Command::Title)?,
            Key::Char('t') => self.command(Command::Tag)?,
            Key::Char('a') => self.command(Command::Alias)?,
            Key::Char('l') => self.command(Command::Related)?,
            Key::Char('p') => self.command(Command::Paths)?,
            Key::Char('o') => self.command(Command::Open(false))?,
            Key::Char('O') => self.command(Command::Open(true))?,
            Key::Char('m') => self.command(Command::Move)?,
            Key::Char('u') => self.command(Command::Undo)?,
            Key::Char('i') => self.command(Command::Ask)?,
            _ => {}
        }
        Ok(false)
    }
}
