use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind as Mouse};

fn shift(n: usize, by: isize, count: usize) -> usize {
    n.saturating_add_signed(by).min(count.saturating_sub(1))
}

impl Deck<'_> {
    pub(super) fn find(&mut self, query: String, files: bool) -> Result<()> {
        ensure!(
            !query.trim().is_empty() && query.chars().count() <= 200,
            "请填写 1 到 200 字"
        );
        self.lookup = None;
        self.generation += 1;
        if self.old.db.path().is_none_or(str::is_empty) {
            let rows = ws::find(self.old.db, &query, files)?;
            return self.show_matches(query, files, rows);
        }
        let workspace = self.old.name.to_owned();
        let key = workspace.clone();
        let q = query.clone();
        let interrupt = Arc::new(std::sync::Mutex::new(None));
        let handle = interrupt.clone();
        let (ready, notice) = std::sync::mpsc::channel();
        let job = thread::spawn(move || {
            let conn = db::open(&key, false)?;
            *handle.lock().unwrap() = Some(conn.get_interrupt_handle());
            if Arc::strong_count(&handle) == 1 {
                return Ok(Vec::new());
            }
            let result = ws::find(&conn, &q, files);
            let _ = ready.send(());
            result
        });
        self.lookup = Some(Lookup {
            workspace,
            generation: self.generation,
            query,
            files,
            job: Some(job),
            interrupt,
        });
        // 合并同一帧内完成的查询，避免先重绘旧页。
        if notice.recv_timeout(Duration::from_millis(50)).is_ok() {
            return self.finish_find();
        }
        self.old.message = self.old.look.t("查找中", "Searching").into();
        Ok(())
    }
    pub(super) fn finish_find(&mut self) -> Result<()> {
        let Some(mut search) = self.lookup.take() else {
            return Ok(());
        };
        if search.workspace != self.old.name || search.generation != self.generation {
            return Ok(());
        }
        let rows = search
            .job
            .take()
            .unwrap()
            .join()
            .map_err(|_| anyhow::anyhow!("查找中断"))??;
        self.show_matches(search.query.clone(), search.files, rows)
    }
    fn show_matches(&mut self, query: String, files: bool, rows: Vec<Value>) -> Result<()> {
        let mut view = View::new(Page::Search, rows);
        view.query = query;
        view.files_only = files;
        self.old.message.clear();
        if let Some(term) = view
            .query
            .split_whitespace()
            .find(|s| s.contains(':') && !s.contains(['\\', '/']) && !ws::condition(s))
        {
            self.old.message = format!("{}  {term}", self.old.look.t("按原文查找", "Literal text"));
        }
        if self.view.page == Page::Search && self.view.query == view.query {
            let id = self.id();
            if !id.is_empty() {
                view.keep(id);
            }
            self.view = view;
        } else {
            if self.legacy || self.old.desk.is_some() {
                self.return_adapter = Some(self.stack.len());
                self.legacy = false;
                self.parked = self.old.desk.take();
            }
            self.switch(view);
        }
        self.select_result()
    }
    pub(super) fn select_result(&mut self) -> Result<()> {
        self.view.scroll = 0;
        self.view.detail = if self.current()["case"] == 1 && self.view.page == Page::Search {
            Value::Null
        } else if self.current()["case"] == 1 {
            crate::materials::check(self.old.db, self.id(), None)?
        } else if self.current()["suggestion"] == 1 {
            catalog::drafts::detail(self.old.db, self.current())?
        } else if self.view.page == Page::Search
            && !self.id().is_empty()
            && !self.id().starts_with("item:")
        {
            let mut r = catalog::get_record(self.old.db, self.id())?;
            for k in ["reason", "snippet", "evidence_hit"] {
                r[k] = self.current()[k].clone();
            }
            r
        } else {
            Value::Null
        };
        if self.view.page == Page::Search {
            self.fetch_source()?;
        }
        Ok(())
    }
    fn focus(&mut self, zone: Zone) -> Result<()> {
        if zone != Zone::Side && self.view.preview.from.is_some() {
            self.toggle_paths()
        }
        let v = &mut self.view;
        if v.zone == Zone::Feed && zone != Zone::Feed {
            self.events = ws::events(self.old.db)?;
            v.feed = 0;
        }
        v.zone = zone;
        Ok(())
    }
    fn cycle(&mut self, reverse: bool) -> Result<()> {
        let mut order = vec![Zone::Nav, Zone::Main];
        if !self.view.rows.is_empty() {
            order.push(Zone::Side);
        }
        if self.view.page == Page::Home && !self.events.is_empty() {
            order.push(Zone::Feed);
        }
        let i = order.iter().position(|z| *z == self.view.zone).unwrap_or(0);
        self.focus(order[(i + if reverse { order.len() - 1 } else { 1 }) % order.len()])
    }
    fn select(&mut self, zone: Zone, index: usize) -> Result<()> {
        if self.view.page == Page::Monitor {
            return self.monitor_select(zone, index);
        }
        if recall::local(self.view.page) {
            return self.recall_select(zone, index);
        }
        if archive::local(self.view.page) {
            return self.archive_select(zone, index);
        }
        let view = &mut self.view;
        match zone {
            Zone::Feed => view.feed = index,
            Zone::Nav if view.page != Page::Projects => self.nav = index,
            Zone::Main if view.page == Page::Projects => {
                if view.side != index {
                    view.side = index;
                    view.scroll = 0;
                    self.fetch_source()?;
                }
            }
            Zone::Side if view.preview.from.is_some() => {
                view.preview.index = index.min(view.preview.data.paths.len().saturating_sub(1))
            }
            Zone::Side => view.scroll = index,
            _ if view.page == Page::Detail => view.body_scroll = index,
            _ => {
                if view.pos != index {
                    if view.page == Page::Projects {
                        if let Some(row) = view.rows.get(view.pos) {
                            let path = view
                                .side
                                .checked_sub(project::BUTTONS)
                                .and_then(|n| view.docs.get(n))
                                .map(|r| field(r, "path").to_owned())
                                .unwrap_or_default();
                            view.groups
                                .cursors
                                .insert(field(row, "id").to_string(), (view.side, path));
                        }
                    }
                    view.pos = index;
                    view.scroll = 0;
                    if view.page == Page::Projects {
                        view.side = 0;
                        self.load_docs(true)?;
                    } else if matches!(view.page, Page::Search | Page::Review) {
                        self.select_result()?;
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) fn stat_slice(&mut self, i: usize, target: usize) -> Result<()> {
        let start = target / ws::STAT_PAGE * ws::STAT_PAGE;
        self.view.rows = ws::stat_rows(self.old.db, i, start)?;
        self.view.start = start;
        self.view.pos = (target - start).min(self.view.rows.len().saturating_sub(1));
        Ok(())
    }

    pub(super) fn move_by(&mut self, zone: Zone, step: isize) -> Result<()> {
        if self.view.page == Page::Monitor {
            return self.monitor_step(zone, step);
        }
        let v = &self.view;
        let (index, count) = match zone {
            Zone::Feed => (v.feed, self.events.len()),
            Zone::Nav if matches!(v.page, Page::Research | Page::Palace) => (v.pos, v.rows.len()),
            Zone::Nav if v.page == Page::Timeline => (v.side, v.docs.len()),
            Zone::Main if v.page == Page::Research => (v.side, self.study_actions().len()),
            Zone::Main if v.page == Page::Palace => (v.side, v.docs.len()),
            Zone::Nav if v.page == Page::Review => (v.pos, v.rows.len()),
            Zone::Nav if matches!(v.page, Page::Library | Page::Museum) => (v.side, v.docs.len()),
            Zone::Main if v.page == Page::Review => (v.side, array(&v.detail, "fields").len()),
            Zone::Nav if v.page != Page::Projects => {
                (self.nav, PAGES.len() + self.visible_stats().len())
            }
            Zone::Main if v.stat.is_some() => {
                let i = v.stat.unwrap();
                let target = shift(v.start + v.pos, step, self.stats[i]);
                if !(v.start..v.start + v.rows.len()).contains(&target) {
                    self.stat_slice(i, target)?;
                    return self.select_result();
                }
                return self.select(zone, target - v.start);
            }
            Zone::Main if v.page == Page::Projects => {
                let index = v.side.saturating_sub(project::BUTTONS - 1);
                let next = shift(index, step, v.docs.len() + 1);
                let side = if next == 0 {
                    if index == 0 && step != isize::MIN {
                        v.side
                    } else {
                        0
                    }
                } else {
                    next + project::BUTTONS - 1
                };
                return self.select(zone, side);
            }
            Zone::Main if v.page == Page::Home && v.rows.is_empty() => (v.pos, 3),
            Zone::Main if v.page == Page::Search && v.rows.is_empty() => {
                (v.pos, self.empty_search().len())
            }
            Zone::Side if v.preview.from.is_some() => (v.preview.index, v.preview.data.paths.len()),
            Zone::Side => (v.scroll, usize::MAX),
            _ if v.page == Page::Detail => (v.body_scroll, usize::MAX),
            _ => (v.pos, v.rows.len()),
        };
        self.select(zone, shift(index, step, count))
    }
    fn mouse(&mut self, e: MouseEvent) -> Result<()> {
        if std::env::var_os("OLYMPUS_NO_MOUSE").is_some() {
            return Ok(());
        }
        let point = (e.column, e.row).into();
        if matches!(e.kind, Mouse::ScrollUp | Mouse::ScrollDown) {
            if let Some(d) = &self.old.desk {
                if d.table_area.contains(point) {
                    self.old.desk_key(if e.kind == Mouse::ScrollUp {
                        Key::Up
                    } else {
                        Key::Down
                    })?;
                }
                return Ok(());
            }
            let g = if self.view.page == Page::Monitor {
                control::grid(self.size, self.view.zone)
            } else {
                Grid::new(self.size, self.view.zone, self.view.page == Page::Home)
            };
            for (r, z) in [
                (g.main, Zone::Main),
                (g.detail, Zone::Side),
                (g.nav, Zone::Nav),
                (g.events, Zone::Feed),
            ] {
                if r.contains(point) {
                    return self.move_by(z, if e.kind == Mouse::ScrollUp { -1 } else { 1 });
                }
            }
            return Ok(());
        }
        let Mouse::Down(button) = e.kind else {
            return Ok(());
        };
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(point))
            .map(|(_, h)| *h);
        if button == MouseButton::Right {
            if let (Some(Hit::ToolRow(i)), Some(d)) = (hit, self.old.desk.as_mut()) {
                d.choose_row(i);
            }
            if let Some(Hit::Select(z, i)) = hit {
                self.focus(z)?;
                self.select(z, i)?;
            }
            self.palette();
            return Ok(());
        }
        if button != MouseButton::Left {
            return Ok(());
        }
        let Some(hit) = hit else { return Ok(()) };
        let double = self
            .last_click
            .is_some_and(|(h, then)| h == hit && then.elapsed() < Duration::from_millis(460));
        self.last_click = if double {
            None
        } else {
            Some((hit, Instant::now()))
        };
        match hit {
            Hit::Press(key) => self.handle(Event::Key(crossterm::event::KeyEvent::from(key))),
            Hit::ToolRow(i) => {
                if let Some(d) = &mut self.old.desk {
                    d.choose_row(i);
                    if double {
                        self.old.desk_key(Key::Enter)?;
                    }
                }
                Ok(())
            }
            Hit::Act(a) => self.direct(a),
            Hit::Navigate(page) => self.navigate(page),
            Hit::Select(z, i) => {
                self.focus(z)?;
                self.select(z, i)?;
                if double
                    || (self.view.page == Page::Projects && z == Zone::Main && i < project::BUTTONS)
                {
                    self.enter()?;
                }
                Ok(())
            }
        }
    }
    fn viewpoint(&mut self) -> Result<()> {
        let l = self.old.look;
        if !self.id().is_empty() && !self.id().contains(':') {
            self.menu(
                l.t("视角", "View"),
                [Page::Library, Page::Museum, Page::Timeline, Page::Palace]
                    .into_iter()
                    .map(|p| (p.name(l).into(), Action::Lens(p)))
                    .collect(),
            );
        } else {
            self.old.message = l.t("此项没有其他视角", "No other views").into();
        }
        Ok(())
    }
    pub(super) fn handle(&mut self, event: Event) -> Result<()> {
        if let Some(old) = self.view.reading {
            let offsets = (self.view.body_scroll, self.view.scroll);
            if offsets != old && offsets.0 <= i64::MAX as usize && offsets.1 <= i64::MAX as usize {
                ws::workset::save_reading(self.old.db, self.current(), offsets)?;
                self.view.reading = Some(offsets);
            }
        }
        let code = key(&event);
        if self.modal.is_some() {
            return self.modal_event(event);
        }
        if !matches!(self.old.overlay, Overlay::None) {
            if matches!(&self.old.overlay,Overlay::Sheet(s) if s.title==self.old.look.t("操作帮助","Help"))
                && matches!(code, Some(Key::Char('a' | 'A')))
            {
                return self.direct(Action::About);
            }
            self.old.overlay_event(event)?;
            if matches!(self.old.overlay, Overlay::None) {
                self.refresh()?;
            }
            return Ok(());
        }
        if let Event::Mouse(e) = event {
            if self.legacy
                && self.old.desk.is_none()
                && matches!(e.kind, Mouse::ScrollUp | Mouse::ScrollDown)
            {
                let key = if e.kind == Mouse::ScrollUp {
                    Key::Up
                } else {
                    Key::Down
                };
                self.old
                    .handle(Event::Key(crossterm::event::KeyEvent::from(key)))?;
                return Ok(());
            }
            return self.mouse(e);
        }
        let Some(k) = code else { return Ok(()) };
        self.old.message.clear();
        if self.lookup.is_some() {
            self.lookup = None;
            self.generation += 1;
            if k == Key::Esc {
                return Ok(());
            }
        }
        if ctrl(&event, 'c') {
            return self.direct(Action::Quit);
        }
        if ctrl(&event, 'n') {
            return self.direct(Action::Note);
        }
        if ctrl(&event, 'k') {
            return self.direct(Action::Prompt(Prompt::Query));
        }
        if ctrl(&event, 'p') {
            self.palette();
            return Ok(());
        }
        if ctrl(&event, 'z') {
            return self.direct(Action::UndoNote);
        }
        if self.legacy || self.old.desk.is_some() {
            if k == Key::Esc && self.old.desk.is_none() && self.old.query.is_empty() {
                return self.back();
            }
            if self.old.handle(event)? {
                return self.direct(Action::Quit);
            }
            if !self.legacy && self.old.desk.is_none() {
                self.refresh()?;
            }
            return Ok(());
        }
        if self.monitor_key(k)? {
            return Ok(());
        }
        if self.recall_key(k)? {
            return Ok(());
        }
        if self.archive_key(k)? {
            return Ok(());
        }
        let zone = self.view.zone;
        let per_page = Grid::new(self.size, zone, self.view.page == Page::Home)
            .main
            .height
            .saturating_sub(3)
            .max(1) as isize;
        match k {
            Key::Char('q') => self.direct(Action::Quit)?,
            Key::Right | Key::Left
                if self.view.page == Page::Projects
                    && zone == Zone::Main
                    && self.view.side < project::BUTTONS =>
            {
                let n = project::BUTTONS;
                self.select(
                    zone,
                    (self.view.side + if k == Key::Right { 1 } else { n - 1 }) % n,
                )?;
            }
            Key::Char('w' | '[' | ']')
                if self.doc().is_some() && zone == Zone::Main && !self.old.demo() =>
            {
                let by = match k {
                    Key::Char('[') => -1,
                    Key::Char(']') => 1,
                    _ => 0,
                };
                if by == 0 || self.doc().is_some_and(|d| d["favorite"].is_number()) {
                    self.direct(Action::Favorite(by))?;
                }
            }
            Key::Char('h')
                if matches!(self.view.page, Page::Projects | Page::Home)
                    || self.view.reading.is_some() =>
            {
                self.direct(Action::PreviousProject)?
            }
            Key::Char('d') if self.view.page == Page::Search || self.doc().is_some() => {
                self.toggle_paths()
            }
            Key::Esc if self.view.preview.from.is_some() => self.toggle_paths(),
            Key::Esc if !self.view.query.is_empty() && self.view.page != Page::Search => {
                self.view.query.clear();
                self.refresh()?;
            }
            Key::Esc => self.back()?,
            Key::Char('1') => self.focus(Zone::Nav)?,
            Key::Char('2') => self.focus(Zone::Main)?,
            Key::Char('3') => self.focus(Zone::Side)?,
            Key::Up | Key::Char('k') => self.move_by(zone, -1)?,
            Key::Down | Key::Char('j') => self.move_by(zone, 1)?,
            Key::PageUp => self.move_by(zone, -per_page)?,
            Key::PageDown => self.move_by(zone, per_page)?,
            Key::Home => self.move_by(zone, isize::MIN)?,
            Key::End => self.move_by(zone, isize::MAX)?,
            Key::Tab if self.view.page == Page::Search && self.view.stat.is_none() => {
                self.direct(Action::FilterFiles)?
            }
            Key::Tab | Key::Right => self.cycle(false)?,
            Key::BackTab | Key::Left => self.cycle(true)?,
            Key::Enter => self.enter()?,
            Key::F(2) => self.viewpoint()?,
            Key::F(3) => self.old.look.next_theme(),
            Key::F(4) => self.old.open_desk(super::super::desk::Page::Processes)?,
            Key::F(5) => self.old.open_desk(super::super::desk::Page::Files)?,
            Key::F(6) if !self.old.demo() => {
                self.old.open_recent()?;
                self.legacy = self.old.desk.is_none();
            }
            Key::Char('/')
                if self.view.page == Page::Projects
                    && zone == Zone::Main
                    && !self.id().is_empty() =>
            {
                self.form(Prompt::Document)
            }
            Key::Char('/') => self.form(if matches!(self.view.page, Page::Home | Page::Search) {
                Prompt::Query
            } else {
                Prompt::Filter
            }),
            Key::Char('?') => self.help(),
            Key::Char('b') if self.current()["kind"] == "project" => self.direct(Action::Pin)?,
            Key::Char('.') if self.current()["kind"] == "project" => self.form(Prompt::Next),
            Key::Char('o') => self.locate(false)?,
            Key::Char('O') => self.locate(true)?,
            Key::Char('f') => self.direct(Action::Files)?,
            Key::Char('r') => self.direct(Action::Register)?,
            Key::Char('g') if !self.old.demo() => self.direct(Action::Access)?,
            Key::Char('I') if !self.old.demo() => self.bridge(Command::Model)?,
            Key::Char('c') if !self.old.demo() => self.bridge(Command::Ocr)?,
            Key::Char('v') => self.bridge(Command::Text(false))?,
            Key::Char('s') => self.bridge(Command::Scan)?,
            Key::Char('x') => self.bridge(Command::Cancel)?,
            Key::Char('n') => self.bridge(Command::New)?,
            Key::Char('e') => self.bridge(Command::Title)?,
            Key::Char('t') => self.bridge(Command::Tag)?,
            Key::Char('a') => self.bridge(Command::Alias)?,
            Key::Char('l') => self.bridge(Command::Related)?,
            Key::Char('p') => self.bridge(Command::Paths)?,
            Key::Char('m') => self.bridge(Command::Move)?,
            Key::Char('u') => self.bridge(Command::Undo)?,
            Key::Char('i') => self.bridge(Command::Ask)?,
            _ => {}
        }
        Ok(())
    }
}
