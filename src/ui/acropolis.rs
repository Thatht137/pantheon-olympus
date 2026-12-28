mod actions;
mod archive;
mod clipboard;
mod control;
mod home;
mod interaction;
mod layout;
mod modal;
mod project;
mod recall;
mod source;
#[cfg(test)]
mod tests;

use super::{
    ctrl, icons, key,
    paint::{fit, offset},
    view::{label, wrap},
    work::{array, field, Section},
    App, Command, Editor, Event, Key, Look, Overlay, Screen,
};
use crate::{catalog, db, files, monitor, workspace as ws};
use anyhow::{ensure, Context, Result};
pub(super) use layout::hints as overlay_hints;
use layout::Grid;
use ratatui::{layout::Rect, widgets::Block, Frame};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Debug, Eq)]
enum Page {
    Home,
    Projects,
    Research,
    Library,
    Museum,
    Palace,
    Timeline,
    Review,
    Monitor,
    Search,
    Detail,
}
const PAGES: [Page; 9] = [
    Page::Home,
    Page::Projects,
    Page::Research,
    Page::Library,
    Page::Museum,
    Page::Palace,
    Page::Timeline,
    Page::Review,
    Page::Monitor,
];

impl Page {
    fn number(self) -> usize {
        self as usize
    }
    fn en(self) -> &'static str {
        [
            "OVERVIEW", "PROJECTS", "RESEARCH", "LIBRARY", "MUSEUM", "PALACE", "TIMELINE",
            "REVIEW", "MONITOR", "SEARCH", "DETAIL",
        ][self.number()]
    }
    fn name(self, l: Look) -> &'static str {
        l.t(
            [
                "总览",
                "项目",
                "科研",
                "图书馆",
                "博物馆",
                "思想宫殿",
                "时间线",
                "材料审核",
                "监控",
                "全库查找",
                "档案",
            ][self.number()],
            [
                "Overview", "Projects", "Research", "Library", "Museum", "Palace", "Timeline",
                "Review", "Monitor", "Search", "Record",
            ][self.number()],
        )
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Zone {
    Nav,
    Main,
    Side,
    Feed,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Prompt {
    Note,
    Query,
    Document,
    Filter,
    Next,
    Goal,
    Keyword,
    Associate,
    Destination,
    LocatePath,
    Recall(recall::Input),
    Manage(control::Input),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Page(Page),
    Lens(Page),
    Archive(archive::Op),
    Recall(recall::Op),
    Manage(control::Op),
    Prompt(Prompt),
    Note,
    Register,
    Featured,
    Demo,
    Home,
    Resume,
    PreviousProject,
    Stat(usize),
    Favorite(i32),
    SelectDoc(usize),
    Back,
    UndoNote,
    LastNote,
    NoteSource,
    Pin,
    Startup,
    Git,
    Folder,
    Files,
    Access,
    Help,
    About,
    Choose,
    Changes,
    Settings,
    Legacy,
    History,
    ClearHistory,
    RemoveIndex,
    RefreshGit,
    Previous,
    PickStop,
    UseStop(usize),
    SkipStop,
    Tool(Key),
    ConfirmClear,
    Quit,
    Close,
    Reset,
    FilterFiles,
    DropFilter(Option<usize>),
    Coverage,
    Question,
    Fold(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Navigate(Page),
    Select(Zone, usize),
    Act(Action),
    Press(Key),
    ToolRow(usize),
}
enum Modal {
    Form {
        prompt: Prompt,
        editor: Editor,
        source: bool,
    },
    Menu {
        title: String,
        items: Vec<(String, Action)>,
        filter: Editor,
        pos: usize,
    },
    Confirm {
        title: String,
        lines: Vec<String>,
        action: Action,
        yes: bool,
    },
    NoteExit {
        prompt: Prompt,
        draft: String,
        source: bool,
        pos: usize,
    },
}

struct View {
    page: Page,
    zone: Zone,
    pos: usize,
    side: usize,
    feed: usize,
    feed_rows: Vec<Value>,
    scroll: usize,
    body_scroll: usize,
    stat: Option<usize>,
    start: usize,
    reading: Option<(usize, usize)>,
    reader: source::Reader,
    preview: source::Preview,
    query: String,
    rows: Vec<Value>,
    docs: Vec<Value>,
    detail: Value,
    files_only: bool,
    shelf: archive::Shelf,
    recall: recall::State,
    control: control::State,
    groups: project::Groups,
}

impl View {
    fn new(page: Page, rows: Vec<Value>) -> Self {
        Self {
            page,
            zone: Zone::Main,
            pos: 0,
            side: 0,
            feed: 0,
            feed_rows: vec![],
            scroll: 0,
            body_scroll: 0,
            stat: None,
            start: 0,
            reading: None,
            reader: source::Reader::default(),
            preview: source::Preview::default(),
            query: String::new(),
            rows,
            docs: vec![],
            detail: Value::Null,
            files_only: false,
            shelf: archive::Shelf::default(),
            recall: recall::State::default(),
            control: control::State::default(),
            groups: project::Groups::default(),
        }
    }
    fn keep(&mut self, id: &str) {
        self.pos = self
            .rows
            .iter()
            .position(|r| field(r, "id") == id)
            .unwrap_or_else(|| self.pos.min(self.rows.len().saturating_sub(1)));
    }
}

struct Lookup {
    workspace: String,
    generation: u64,
    query: String,
    files: bool,
    job: Option<JoinHandle<Result<Vec<Value>>>>,
    interrupt: Arc<std::sync::Mutex<Option<rusqlite::InterruptHandle>>>,
}
impl Drop for Lookup {
    fn drop(&mut self) {
        if let Ok(lock) = self.interrupt.lock() {
            if let Some(h) = lock.as_ref() {
                h.interrupt();
            }
        }
    }
}

struct GitJob {
    worker: JoinHandle<Result<Value>>,
    updates: std::sync::mpsc::Receiver<Value>,
}

fn merge_git(rows: &mut Vec<Value>, row: Value) -> bool {
    if let Some(old) = rows
        .iter_mut()
        .find(|r| r["project_id"] == row["project_id"] && r["path"] == row["path"])
    {
        if row["state"] == "head"
            && old["state"] == "ready"
            && old["branch"] == row["branch"]
            && old["commit"] == row["commit"]
        {
            return false;
        }
        *old = row;
    } else {
        rows.push(row);
    }
    true
}

struct Deck<'a> {
    old: App<'a>,
    view: View,
    stack: Vec<View>,
    nav: usize,
    events: Vec<Value>,
    stats: [usize; 5],
    pulse: monitor::pulse::Pulse,
    control: control::Control,
    observer: Option<crate::memory::Background>,
    git: Value,
    git_job: Option<GitJob>,
    stop: Arc<AtomicBool>,
    hits: Vec<(Rect, Hit)>,
    choices: Vec<(Rect, usize)>,
    form_keys: [Rect; 2],
    last_click: Option<(Hit, Instant)>,
    modal: Option<Modal>,
    pending: Value,
    confirm_scroll: usize,
    legacy: bool,
    return_adapter: Option<usize>,
    parked: Option<super::desk::Desk>,
    choose: bool,
    open_demo: bool,
    close: bool,
    last_note: String,
    synonyms: std::collections::HashMap<String, String>,
    draft: String,
    lookup: Option<Lookup>,
    sources: Option<std::sync::mpsc::Sender<source::Request>>,
    generation: u64,
    size: Rect,
    last_time: Instant,
    version: i64,
}
impl Drop for Deck<'_> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl<'a> Deck<'a> {
    fn new(old: App<'a>) -> Result<Self> {
        let db = old.db;
        let mut view = View::new(Page::Home, ws::projects(db, false)?);
        if let Some(id) = ws::last(db)? {
            view.keep(&id)
        }
        let mut deck = Self {
            pulse: monitor::pulse::Pulse::start(old.demo()),
            control: control::Control::open(db)?,
            observer: crate::memory::Background::start(db, old.name)?,
            old,
            view,
            stack: vec![],
            nav: 0,
            events: ws::events(db)?,
            stats: ws::stats(db)?,
            git: monitor::cached_repositories(db)?,
            git_job: None,
            stop: Arc::default(),
            hits: vec![],
            choices: vec![],
            form_keys: [Rect::default(); 2],
            last_click: None,
            modal: None,
            pending: Value::Null,
            confirm_scroll: 0,
            legacy: false,
            return_adapter: None,
            parked: None,
            choose: false,
            open_demo: false,
            close: false,
            last_note: String::new(),
            synonyms: db
                .prepare("SELECT word,synonym FROM keywords")?
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get::<_, String>(1)?.to_lowercase()))
                })?
                .collect::<rusqlite::Result<_>>()?,
            draft: String::new(),
            lookup: None,
            sources: None,
            generation: 0,
            size: Rect::new(0, 0, 136, 31),
            last_time: Instant::now(),
            version: db.query_row("PRAGMA data_version", [], |r| r.get(0))?,
        };
        deck.git_refresh()?;
        Ok(deck)
    }
    fn current(&self) -> &Value {
        self.view.rows.get(self.view.pos).unwrap_or(&Value::Null)
    }
    fn id(&self) -> &str {
        field(self.current(), "id")
    }
    fn repository(&self, id: &str) -> &Value {
        let Some(project) = self
            .view
            .rows
            .iter()
            .find(|p| p["id"] == id && p["git_enabled"] == 1)
        else {
            return &Value::Null;
        };
        array(&self.git, "rows")
            .iter()
            .find(|r| field(r, "project_id") == id && project["path"] == r["path"])
            .unwrap_or(&Value::Null)
    }
    fn git_refresh(&mut self) -> Result<()> {
        if self.old.demo() || self.git_job.is_some() || self.old.db.path().is_none_or(str::is_empty)
        {
            return Ok(());
        }
        if !self
            .old
            .db
            .prepare("SELECT 1 FROM project_state WHERE git_enabled=1 LIMIT 1")?
            .exists([])?
        {
            self.git = Value::Null;
            return Ok(());
        }
        let work = self.old.name.to_owned();
        let stop = self.stop.clone();
        let (tx, updates) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            let db = db::open(&work, false)?;
            monitor::approved_repositories(&db, &stop, Some(&tx))
        });
        self.git_job = Some(GitJob { worker, updates });
        Ok(())
    }
    fn hit(&mut self, r: Rect, hit: Hit) {
        if !r.is_empty() {
            self.hits.push((r, hit))
        }
    }
    fn switch(&mut self, v: View) {
        self.generation += 1;
        self.lookup = None;
        if self.stack.len() >= 48 {
            self.stack.remove(0);
        }
        self.nav = self.nav.min(PAGES.len() - 1);
        if v.page.number() < PAGES.len() {
            self.nav = v.page.number();
        }
        if self.view.zone == Zone::Feed {
            self.view.feed_rows = std::mem::take(&mut self.events);
        }
        self.stack.push(std::mem::replace(&mut self.view, v));
    }
    fn back(&mut self) -> Result<()> {
        self.lookup = None;
        self.generation += 1;
        if self.legacy || self.old.desk.is_some() {
            self.old.desk = None;
            self.legacy = false;
            self.refresh()?;
            return Ok(());
        }
        if let Some(view) = self.stack.pop() {
            self.view = view;
            if self.view.zone == Zone::Feed {
                self.events = std::mem::take(&mut self.view.feed_rows);
            }
            if self.return_adapter == Some(self.stack.len()) {
                self.return_adapter = None;
                self.old.desk = self.parked.take();
                self.legacy = self.old.desk.is_none();
            }
            if self.view.page.number() < PAGES.len() {
                self.nav = self.view.page.number();
            }
            if matches!(
                self.view.page,
                Page::Home | Page::Projects | Page::Monitor | Page::Search
            ) || archive::local(self.view.page)
                || recall::local(self.view.page)
            {
                self.refresh()?;
            }
        } else {
            self.view.zone = Zone::Main;
        }
        Ok(())
    }
    fn refresh(&mut self) -> Result<()> {
        let db = self.old.db;
        self.stats = ws::stats(db)?;
        self.control.recent = crate::tasks::history(db)?;
        if self.view.page == Page::Monitor {
            self.load_monitor()?;
        }
        if self.view.zone != Zone::Feed {
            self.events = ws::events(db)?;
        }
        if matches!(self.view.page, Page::Home | Page::Projects) {
            let id = self.id().to_owned();
            self.view.rows = ws::projects(db, self.view.page == Page::Projects)?;
            if !self.view.query.is_empty() {
                let q = self.view.query.to_lowercase();
                self.view
                    .rows
                    .retain(|r| r.to_string().to_lowercase().contains(&q));
            }
            if self.view.page == Page::Projects {
                self.view.filter_projects();
            }
            self.view.keep(&id);
            if self.view.page == Page::Projects {
                self.load_docs(false)?;
            }
        } else if self.view.page == Page::Search {
            if let Some(i) = self.view.stat {
                let pos = self.view.start + self.view.pos;
                let id = self.id().to_owned();
                let path = field(self.current(), "path").to_owned();
                self.stat_slice(i, pos.min(self.stats[i].saturating_sub(1)))?;
                if let Some(at) = self
                    .view
                    .rows
                    .iter()
                    .position(|r| field(r, "id") == id && field(r, "path") == path)
                {
                    self.view.pos = at;
                }
            }
            self.select_result()?;
        } else if archive::local(self.view.page) {
            self.reload_archive()?;
        } else if recall::local(self.view.page) {
            self.reload_recall()?;
        }
        Ok(())
    }
    fn editing(&self) -> bool {
        matches!(self.modal, Some(Modal::Form { .. } | Modal::Menu { .. }))
            || matches!(&self.old.overlay, Overlay::Input { .. })
            || matches!(&self.old.overlay,Overlay::Menu(m) if m.filter.is_some())
    }
    fn tick(&mut self) -> Result<bool> {
        let old = self.old.busy() || self.old.desk.as_ref().is_some_and(|d| d.polling());
        let updates = self.old.watch.as_ref().is_some_and(|w| w.pending());
        if old || updates {
            self.old.tick()?;
        }
        let mut changed = self.poll_jobs()? || old || updates;
        if let Some(worker) = &mut self.observer {
            if worker.check()? {
                self.observer = None;
            }
        }
        if let Some(job) = &self.git_job {
            if let Some(rows) = self.git.get_mut("rows").and_then(Value::as_array_mut) {
                for row in job.updates.try_iter() {
                    changed |= merge_git(rows, row);
                }
            }
        }
        if self
            .git_job
            .as_ref()
            .is_some_and(|t| t.worker.is_finished())
        {
            let fresh = self
                .git_job
                .take()
                .unwrap()
                .worker
                .join()
                .map_err(|_| anyhow::anyhow!("读取 Git 中断"))??;
            monitor::remember_repositories(self.old.db, &fresh)?;
            self.git = fresh;
            changed = true;
        }
        if self.modal.is_none()
            && matches!(self.old.overlay, Overlay::None)
            && self
                .lookup
                .as_ref()
                .is_some_and(|j| j.job.as_ref().is_some_and(JoinHandle::is_finished))
        {
            self.finish_find()?;
            changed = true;
        }
        changed |= self.view.preview.poll()?;
        if self.last_time.elapsed() >= Duration::from_secs(1) {
            self.last_time = Instant::now();
            let version = self
                .old
                .db
                .query_row("PRAGMA data_version", [], |r| r.get(0))?;
            if self.version != version
                && self.modal.is_none()
                && matches!(self.old.overlay, Overlay::None)
            {
                self.version = version;
                if let Some(d) = &mut self.old.desk {
                    d.arrivals(self.old.db)?;
                }
                self.refresh()?;
            }
            changed = true;
        }
        let fresh = self.pulse.poll(
            !self.legacy
                && self.old.desk.is_none()
                && matches!(self.view.page, Page::Home | Page::Monitor),
        );
        if self.view.page == Page::Monitor && self.modal.is_none() && (fresh || (old || updates)) {
            self.monitor_tick()?;
        }
        Ok(fresh || changed)
    }
    fn draw(&mut self, f: &mut Frame) {
        self.hits.clear();
        self.choices.clear();
        self.form_keys = [Rect::default(); 2];
        let area = f.area();
        self.size = area;
        let l = self.old.look;
        if self.legacy || self.old.desk.is_some() {
            self.old.draw(f);
            if matches!(self.old.overlay, Overlay::None) && area.height >= 3 {
                let r = layout::part(area, 0, area.height - 1, area.width, 1);
                if self.modal.is_none() {
                    let labels = [("/", l.t("查找", "Find")), ("?", l.t("帮助", "Help"))];
                    let buttons = layout::hints(f, r, l, &labels, "");
                    self.hit(buttons[0], Hit::Press(Key::Char('/')));
                    self.hit(buttons[1], Hit::Press(Key::Char('?')));
                    if let Some(d) = &self.old.desk {
                        self.hits
                            .extend(d.controls.iter().map(|(r, k)| (*r, Hit::Press(*k))));
                        self.hits
                            .extend(d.cells.iter().map(|(r, i)| (*r, Hit::ToolRow(*i))));
                    }
                } else {
                    f.render_widget(ratatui::widgets::Clear, r);
                    self.dialog(f);
                }
            }
            return;
        }
        f.render_widget(Block::default().style(l.base()), area);
        let grid = Grid::new(area, self.view.zone, self.view.page == Page::Home);
        match self.view.page {
            Page::Home => self.home(f, grid),
            Page::Projects => self.project(f, grid),
            Page::Research => self.research(f, grid),
            Page::Palace => self.palace(f, grid),
            Page::Timeline => self.timeline(f, grid),
            Page::Library => self.library(f, grid),
            Page::Museum => self.museum(f, grid),
            Page::Review => self.review(f, grid),
            Page::Monitor => self.monitor_screen(f),
            _ => self.results(f, grid),
        }
        self.chrome(f, grid);
        if self.modal.is_some() {
            self.dialog(f);
        } else if !matches!(self.old.overlay, Overlay::None) {
            self.old.draw_overlay(f, area, grid.bottom, false);
        }
    }
}

pub(super) fn run(old: App<'_>, screen: &mut Screen) -> Result<Option<Look>> {
    let mut deck = Deck::new(old)?;
    let mut redraw = true;
    loop {
        match deck.tick() {
            Ok(changed) => redraw |= changed,
            Err(e) => {
                deck.old.fail(e);
                redraw = true;
            }
        }
        if deck.close {
            break;
        }
        if redraw {
            screen.draw(|f| deck.draw(f))?;
            redraw = false;
        }
        let Some(ev) = screen.next(true, deck.editing())? else {
            continue;
        };
        if matches!(ev,Event::Mouse(m) if matches!(m.kind,crossterm::event::MouseEventKind::Moved|crossterm::event::MouseEventKind::Up(_)|crossterm::event::MouseEventKind::Drag(_)))
        {
            continue;
        }
        if let Err(e) = deck.handle(ev) {
            deck.old.fail(e);
        }
        if deck.close {
            break;
        }
        if deck.open_demo {
            deck.open_demo = false;
            let demo = db::open("demo", true)?;
            let app = App::new(&demo, "demo", deck.old.look)?;
            if let Some(look) = run(app, screen)? {
                return Ok(Some(look));
            }
        }
        redraw = true;
    }
    Ok(deck.choose.then_some(deck.old.look))
}
