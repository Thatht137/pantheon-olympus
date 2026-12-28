use super::*;

impl Deck<'_> {
    pub(super) fn empty_search(&self) -> Vec<(&'static str, Action)> {
        if self.view.stat.is_some() {
            return vec![];
        }
        let l = self.old.look;
        let mut options = vec![];
        if self.view.query.split_whitespace().any(ws::condition) {
            options.push((
                l.t("去掉筛选条件", "Remove filters"),
                Action::DropFilter(None),
            ));
        }
        options.push((
            l.t("修改检索词", "Edit query"),
            Action::Prompt(Prompt::Query),
        ));
        options.push((
            if self.view.files_only {
                l.t("查找全部档案", "Search all records")
            } else {
                l.t("查找文件和路径", "Search file names and paths")
            },
            Action::FilterFiles,
        ));
        options.push((l.t("查看索引范围", "Index coverage"), Action::Coverage));
        if !self.old.demo() {
            options.push((l.t("存为研究问题", "Save a question"), Action::Question))
        }
        options
    }

    pub(super) fn direct(&mut self, a: Action) -> Result<()> {
        let db = self.old.db;
        let id = self.id().to_owned();
        let l = self.old.look;
        match a {
            Action::Page(page) => self.navigate(page)?,
            Action::Stat(i)=>{
                self.stats=ws::stats(db)?;
                if self.stats[i]==0{return Ok(())}
                let mut view=View::new(Page::Search,ws::stat_rows(db,i,0)?);
                view.stat=Some(i);
                self.switch(view);
                self.select_result()?;
            }
            Action::Fold(n) => {
                ensure!(self.view.page == Page::Projects, "请选择项目");
                if n == 5 {
                    self.view.groups.closed.fill(false);
                } else {
                    let flag = &mut self.view.groups.closed[n];
                    *flag = !*flag;
                }
                self.view.side = 0;
                self.refresh()?;
            }
            Action::Archive(op) => self.archive_op(op)?,
            Action::Lens(page) if archive::local(page) => self.archive_page(page, Some(&id))?,
            Action::Lens(page) => self.recall_page(page, Some(&id))?,
            Action::Recall(op) => self.recall_op(op)?,
            Action::Manage(op) => self.manage(op)?,
            Action::Prompt(p) => self.form(p),
            Action::Register => self.old.command(Command::Register)?,
            Action::Note => self.form(Prompt::Note),
            Action::Demo => {
                ensure!(!self.old.demo(), "当前是演示工作区");
                ensure!(self.control.runner.busy() == 0, "请先停止本窗口的任务");
                ensure!(
                    !self.old.busy() && self.draft.is_empty(),
                    "请先处理后台任务和草稿"
                );
                self.open_demo = true;
            }
            Action::Featured => self.legacy_page(Section::Highlights)?,
            Action::Settings => self.legacy_page(Section::Settings)?,
            Action::Access => self.bridge(Command::Handoff)?,
            Action::Help => self.help(),
            Action::About => self.old.command(Command::About)?,
            Action::Choose => {
                ensure!(
                    self.control.runner.busy() == 0 && !self.old.busy(),
                    "请先结束当前任务"
                );
                ensure!(self.draft.is_empty(), "请先处理速记草稿");
                self.choose = true;
                self.close = true;
            }
            Action::Changes => self.old.open_recent()?,
            Action::Legacy => self.bridge(Command::Palette)?,
            Action::Home => self.navigate(Page::Home)?,
            Action::Back => self.back()?,
            Action::Resume => {
                self.navigate(Page::Home)?;
                self.enter()?;
            }
            Action::FilterFiles => self.find(self.view.query.clone(), !self.view.files_only)?,
            Action::DropFilter(skip) => {
                let q = ws::without_filter(&self.view.query, skip);
                if q.is_empty() {
                    self.modal = Some(Modal::Form {
                        prompt: Prompt::Query,
                        editor: Editor::default(),
                        source: false,
                    });
                } else {
                    self.find(q, self.view.files_only)?;
                }
            }
            Action::Coverage => {
                let (files, names) = ws::unindexed(db)?;
                self.old.sheet(
                    l.t("索引范围", "Index coverage"),
                    vec![
                        format!("{}   {files}", l.t("未提取正文", "Files without text")),
                        format!("{}   {names}", l.t("已清点文件名", "Names indexed")),
                    ],
                    None,
                    None,
                )
            }
            Action::Question => {
                self.modal = Some(Modal::Form {
                    prompt: Prompt::Recall(recall::Input::New),
                    editor: Editor::new(&self.view.query),
                    source: false,
                });
            }
            Action::UndoNote => {
                ws::undo_note(db, &self.last_note)?;
                self.last_note.clear();
                self.old.message = l.t("已撤销速记", "Note undone").into();
                self.refresh()?;
            }
            Action::LastNote => self.detail(&self.last_note.clone())?,
            Action::NoteSource => {
                let origin = ws::capture_source(db, &id)?.context("没有速记来源")?;
                let key = field(&origin, "id");
                ensure!(!key.is_empty(), "来源档案已失联");
                if origin["kind"] == "project" {
                    self.resume_project(key, field(&origin, "anchor"))?;
                } else {
                    self.detail(key)?;
                }
            }
            Action::PreviousProject => {
                let current = if self.view.page==Page::Projects { &id } else { field(self.current(),"project") };
                let Some(target)=ws::workset::previous(db,current)? else {
                    self.old.message=l.t("没有上一个项目","No previous project").into();
                    return Ok(());
                };
                if self.view.page==Page::Detail && self.stack.last().is_some_and(|v|v.page==Page::Projects) {
                    self.back()?;
                }
                self.project_page(&target)?;
                ensure!(self.id()==target,"项目已变化");
                if self.doc().is_some(){
                    self.open_doc()?;
                } else if field(self.current(),"anchor").is_empty(){
                    ws::remember(db,&target,"project","","resume")?;
                } else {
                    self.missing_stop();
                }
            }
            Action::SelectDoc(i)=>{
                let row=self.pending[i].take();
                let path=field(&row,"path");
                let docs=ws::docs(db,&id,path)?;
                let index=docs.iter().position(|d|d["path"]==path).context("文件位置已变化")?;
                self.view.docs=docs;
                self.view.zone=Zone::Main;
                self.view.side=project::BUTTONS+index;
                self.view.scroll=0;
                self.fetch_source()?;
            }
            Action::Favorite(shift) => {
                let path=field(self.doc().context("请选择项目文件")?,"path").to_owned();
                ws::workset::favorite(db,&id,&path,shift)?;
                self.load_docs(false)?;
            }
            Action::Pin => {
                let pinned = self.current()["pinned"] == 1;
                ws::configure(db, &id, "pinned", if pinned { "0" } else { "1" })?;
                self.refresh()?;
                self.old.message = l.t("置顶已更新", "Pin updated").into();
            }
            Action::Startup => {
                ensure!(
                    !id.is_empty() && !id.starts_with("item:") && !id.starts_with("draft:"),
                    "请选择档案"
                );
                ws::set(db, "start_object", &id)?;
                self.old.message = l.t("已设为下次入口", "Startup target saved").into();
            }
            Action::Reset => {
                ws::set(db, "start_object", "")?;
                self.old.message = l.t("跟随最近工作", "Resume last activity").into();
            }
            Action::History => {
                let off = ws::preference(db, "history")?.as_deref() == Some("off");
                ws::set(db, "history", if off { "on" } else { "off" })?;
                self.old.message = if off {
                    l.t("历史已开启", "History on")
                } else {
                    l.t("历史已暂停", "History off")
                }
                .into();
            }
            Action::Tool(k) => {
                if self.old.desk.is_some() {
                    self.old.desk_key(k)?;
                }
            }
            Action::RemoveIndex => self.bridge(Command::Remove)?,
            Action::ClearHistory => {
                self.modal = Some(Modal::Confirm {
                    title: l.t("清除工作历史", "Clear work history").into(),
                    lines: vec![
                        self.old.name.into(),
                        l.t(
                            "清除停点、阅读位置和活动记录。保留常用文件、项目、速记和原件。",
                            "Clear history, stops and reading positions. Keep favorites, notes and files.",
                        )
                        .into(),
                    ],
                    action: Action::ConfirmClear,
                    yes: false,
                })
            }
            Action::ConfirmClear => {
                ensure!(!self.old.demo(), "演示只读");
                let tx = db.unchecked_transaction()?;
                tx.execute_batch("DELETE FROM activities; DELETE FROM reading_positions; DELETE FROM work_context; DELETE FROM git_snapshot; DELETE FROM activity_reads; DELETE FROM settings WHERE key='start_object';")?;
                tx.commit()?;
                self.refresh()?;
            }
            Action::Previous => {
                self.old.sheet(
                    l.t("上次位置", "Last location"),
                    vec![
                        field(self.current(), "title").to_owned(),
                        field(self.current(), "anchor").to_owned(),
                    ],
                    None,
                    None,
                );
            }
            Action::PickStop => {
                let rows = if self.current()["kind"] == "project" {
                    self.view
                        .docs
                        .iter()
                        .filter(|r| r["state"] != "missing")
                        .cloned()
                        .collect::<Vec<_>>()
                } else {
                    catalog::rows(db,"SELECT id,title,kind FROM records WHERE status!='archived' AND kind!='file'
                        ORDER BY updated_at DESC,id LIMIT 300",[])?
                };
                ensure!(!rows.is_empty(), "没有可选的档案或项目文件");
                let options = rows
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let name = if r["path"].is_string() {
                            field(r, "path")
                        } else {
                            field(r, "title")
                        };
                        (name.into(), Action::UseStop(i))
                    })
                    .collect();
                self.pending = Value::Array(rows);
                self.menu(l.t("重新指定入口", "New starting point"), options);
            }
            Action::UseStop(i) => {
                let candidate = self.pending.get(i).context("请重新选择")?;
                if self.current()["kind"] == "project" {
                    ensure!(
                        ws::preference(db, "history")?.as_deref() != Some("off"),
                        "工作历史已暂停"
                    );
                    let path = field(candidate, "path");
                    let refreshed = ws::docs(db, &id, path)?;
                    ensure!(
                        refreshed.iter().any(|r| r == candidate),
                        "位置已变更，请重新选择"
                    );
                    ws::remember(db, &id, "project", path, "EDIT")?;
                    self.refresh()?;
                    self.load_docs(true)?;
                } else {
                    let to = field(candidate, "id");
                    ensure!(
                        db.prepare("SELECT 1 FROM records WHERE id=?")?
                            .exists([to])?,
                        "档案已变化，请重新选择"
                    );
                    ws::set(db, "start_object", to)?;
                    self.navigate(Page::Home)?;
                }
                self.pending = Value::Null;
            }
            Action::SkipStop => {
                ws::skip_stop(db, &id, field(self.current(), "anchor"))?;
                self.navigate(Page::Home)?;
            }
            Action::RefreshGit => self.git_refresh()?,
            Action::Git => {
                let enabled = self.current()["git_enabled"] == 1;
                if !enabled {
                    ws::project_folder(db, &id)?;
                    ensure!(
                        db.prepare("SELECT 1 FROM project_paths WHERE record_id=? AND is_git=1")?
                            .exists([&id])?,
                        "此项目没有登记 Git 仓库"
                    );
                }
                ws::configure(db, &id, "git_enabled", if enabled { "0" } else { "1" })?;
                if self.git_job.take().is_some() {
                    self.stop.store(true, Ordering::Relaxed);
                    self.stop = Arc::default();
                }
                self.git = monitor::cached_repositories(db)?;
                self.git_refresh()?;
                self.refresh()?;
            }
            Action::Folder => self.folder()?,
            Action::Files => {
                if self.current()["kind"] == "project" {
                    self.project_page(&id)?;
                    if !self.view.docs.is_empty() {
                        self.view.side = project::BUTTONS;
                    }
                } else {
                    self.prepare_bridge()?;
                    self.old.originals()?;
                }
            }
            Action::Quit | Action::Close if self.control.runner.launching() != 0 => {
                self.old.message = l
                    .t("正在启动，稍后可退出", "Starting, wait before quitting")
                    .into();
            }
            Action::Quit => {
                if self.control.runner.busy() > 0 {
                    self.quit_jobs();
                } else if self.old.busy() || !self.draft.is_empty() {
                    self.modal = Some(Modal::Confirm {
                        title: l.t("退出", "Quit").into(),
                        lines: vec![l
                            .t(
                                "取消后台操作并放弃未保存的草稿",
                                "Cancel background work and discard the draft",
                            )
                            .into()],
                        action: Action::Close,
                        yes: false,
                    });
                } else {
                    self.close = true;
                }
            }
            Action::Close if self.control.runner.busy() == 0 => self.close = true,
            Action::Close => self.quit_jobs(),
        }
        Ok(())
    }

    pub(super) fn prepare_bridge(&mut self) -> Result<()> {
        let id = self.id().to_owned();
        let r = if self.current()["suggestion"] == 1 {
            catalog::drafts::detail(self.old.db, self.current())?
        } else if id.is_empty() || id.contains(':') {
            Value::Null
        } else {
            catalog::get_record(self.old.db, &id)?
        };
        self.old.rows = vec![r.clone()];
        self.old.record = r;
        self.old.pos = 0;
        self.old.section = Section::Home;
        self.old.focus = super::super::work::Focus::Results;
        self.old.query.clear();
        Ok(())
    }
    pub(super) fn bridge(&mut self, cmd: Command) -> Result<()> {
        self.prepare_bridge()?;
        self.old.command(cmd)
    }
    pub(super) fn legacy_page(&mut self, s: Section) -> Result<()> {
        self.old.navigate(s)?;
        self.legacy = true;
        Ok(())
    }
    pub(super) fn project_page(&mut self, id: &str) -> Result<()> {
        let mut v = View::new(Page::Projects, ws::projects(self.old.db, true)?);
        v.filter_projects();
        v.keep(id);
        if self.view.page == Page::Projects {
            self.view = v;
        } else {
            self.switch(v);
        }
        self.nav = 1;
        self.load_docs(true)
    }

    fn resume_project(&mut self, id: &str, path: &str) -> Result<()> {
        self.project_page(id)?;
        ensure!(self.id() == id, "项目已变化");
        if !path.is_empty() {
            self.view.docs = ws::docs(self.old.db, id, path)?;
            if let Some(i) = self.view.docs.iter().position(|d| d["path"] == path) {
                self.view.side = project::BUTTONS + i;
                self.fetch_source()?;
            } else {
                self.view.side = 0;
                self.old.sheet(
                    self.old.look.t("上次位置", "Last location"),
                    vec![path.into()],
                    None,
                    None,
                );
                return Ok(());
            }
        }
        ws::remember(self.old.db, id, "project", "", "resume")
    }

    pub(super) fn navigate(&mut self, page: Page) -> Result<()> {
        self.legacy = false;
        self.old.desk = None;
        let current = self.id().to_owned();
        match page {
            Page::Home => {
                self.stack.clear();
                self.parked = None;
                self.return_adapter = None;
                self.lookup = None;
                self.view = View::new(Page::Home, ws::projects(self.old.db, false)?);
                if let Some(id) = ws::last(self.old.db)? {
                    self.view.keep(&id)
                }
                self.nav = 0;
                self.refresh()?;
            }
            Page::Projects => self.project_page(&current)?,
            Page::Research | Page::Palace | Page::Timeline => self.recall_page(page, None)?,
            Page::Library | Page::Museum | Page::Review => self.archive_page(page, None)?,
            Page::Monitor => self.monitor_page("")?,
            Page::Search => self.form(Prompt::Query),
            Page::Detail => self.detail(&current)?,
        }
        Ok(())
    }

    pub(super) fn detail(&mut self, id: &str) -> Result<()> {
        if id.is_empty() {
            return Ok(());
        }
        let r = if self.current()["kind"] == "file" && self.current()["path"].is_string() {
            crate::materials::inspect(self.old.db, self.current())?
        } else if id.starts_with("item:") || id.starts_with("draft:") {
            self.current().clone()
        } else {
            let mut row = catalog::get_record(self.old.db, id)?;
            if let Some(source) = ws::capture_source(self.old.db, id)? {
                row["note_source"] = source;
            }
            row
        };
        if !id.starts_with("item:") {
            ws::remember(self.old.db, id, field(&r, "kind"), "", "OPEN")?;
        }
        self.switch(View::new(Page::Detail, vec![r]));
        Ok(())
    }

    fn missing_stop(&mut self) {
        let l = self.old.look;
        let mut items = vec![(l.t("上次位置", "Last location").into(), Action::Previous)];
        if self.current()["kind"] == "project" {
            items.push((
                l.t("打开项目目录", "Open project folder").into(),
                Action::Folder,
            ));
        }
        items.push((
            l.t("重新指定入口", "Choose another starting point").into(),
            Action::PickStop,
        ));
        items.push((
            l.t("跳过这次停点", "Skip this stop").into(),
            Action::SkipStop,
        ));
        self.menu(
            l.t("上次位置不可用", "Previous location unavailable"),
            items,
        );
    }

    pub(super) fn open_selected(&mut self) -> Result<()> {
        if self.current()["kind"] == "missing" {
            self.missing_stop();
            return Ok(());
        }
        let id = self.id().to_owned();
        if matches!(
            field(self.current(), "kind"),
            "study" | "experiment" | "research" | "question" | "discovery"
        ) {
            return self.recall_page(Page::Research, Some(&id));
        }
        if self.current()["route"] == "palace" {
            return self.recall_page(Page::Palace, Some(&id));
        }
        if self.current()["route"] == "museum" {
            return self.archive_page(Page::Museum, Some(&id));
        }
        if self.current()["case"] == 1 {
            return self.archive_page(Page::Review, Some(&id));
        }
        if self.current()["kind"] == "project" {
            if self.old.featured.as_ref().is_some_and(|(v, _, _)| v == &id)
                && self.view.page == Page::Projects
            {
                return self.legacy_page(Section::Highlights);
            }
            self.project_page(&id)?;
            ws::remember(self.old.db, &id, "project", "", "resume")?;
        } else if self.current()["suggestion"] == 1 {
            self.prepare_bridge()?;
            self.old.originals()?;
        } else {
            self.detail(&id)?;
        }
        Ok(())
    }

    pub(super) fn enter(&mut self) -> Result<()> {
        if self.view.preview.from.is_some() {
            return self.locate(false);
        }
        if self.view.page == Page::Monitor {
            return self.monitor_enter();
        }
        if recall::local(self.view.page) {
            return self.recall_enter();
        }
        if archive::local(self.view.page) {
            return self.archive_enter();
        }
        if self.view.zone == Zone::Nav {
            if self.view.page == Page::Projects {
                self.view.zone = Zone::Main;
                return Ok(());
            }
            if let Some(&page) = PAGES.get(self.nav) {
                return self.navigate(page);
            }
            if let Some(&index) = self.visible_stats().get(self.nav - PAGES.len()) {
                return self.direct(Action::Stat(index));
            }
            self.nav = 0;
            return Ok(());
        }
        if self.view.zone == Zone::Feed {
            let id = self
                .events
                .get(self.view.feed)
                .map(|e| field(e, "id").to_owned())
                .unwrap_or_default();
            if let Some(item) = self.events.get(self.view.feed) {
                if item["research"] == 1 {
                    let clue = field(item, "clue").to_owned();
                    self.recall_page(Page::Research, Some(&id))?;
                    if !clue.is_empty() {
                        self.recall_op(recall::Op::Compare(
                            self.view
                                .docs
                                .iter()
                                .position(|r| r["id"] == clue)
                                .context("复查来源已变化")?,
                        ))?;
                    }
                    return Ok(());
                }
                if item["kind"] == "project" {
                    let path = if matches!(field(item, "source"), "OPEN" | "EDIT") {
                        field(item, "anchor").to_owned()
                    } else {
                        String::new()
                    };
                    return self.resume_project(&id, &path);
                }
                if item["source"] == "UNDO"
                    && !self
                        .old
                        .db
                        .prepare("SELECT 1 FROM records WHERE id=?")?
                        .exists([&id])?
                {
                    self.old.message = "此项已撤回".into();
                    return Ok(());
                }
            }
            return self.detail(&id);
        }
        if self.view.page == Page::Search && self.view.rows.is_empty() {
            if self.view.stat.is_some() {
                return self.back();
            }
            if let Some((_, action)) = self.empty_search().get(self.view.pos) {
                return self.direct(*action);
            }
            return Ok(());
        }
        if self.view.page == Page::Home && self.view.rows.is_empty() {
            return self
                .direct([Action::Register, Action::Note, Action::Demo][self.view.pos.min(2)]);
        }
        if self.view.page == Page::Projects {
            if self.view.rows.is_empty() {
                if self.view.groups.counts.iter().any(|&n| n > 0) {
                    return self.direct(Action::Fold(5));
                }
                return self.direct(Action::Register);
            }
            let id = self.id().to_owned();
            return match self.view.side {
                0 => {
                    let path = field(self.current(), "anchor").to_owned();
                    if let Some(i) = self.view.docs.iter().position(|d| d["path"] == path) {
                        self.view.side = i + project::BUTTONS;
                        self.open_doc()
                    } else if path.is_empty() {
                        self.detail(&id)
                    } else {
                        self.missing_stop();
                        Ok(())
                    }
                }
                1 => self.manage(control::Op::Tool("editor")),
                2 => self.manage(control::Op::Tool("terminal")),
                3 => self.direct(Action::Files),
                4 => self.manage(control::Op::Jobs),
                5 => {
                    self.project_menu();
                    Ok(())
                }
                _ => self.open_doc(),
            };
        }
        if self.view.page == Page::Detail {
            if self.view.zone == Zone::Side && self.current()["note_source"]["id"].is_string() {
                return self.direct(Action::NoteSource);
            }
            self.view.zone = Zone::Side;
            return Ok(());
        }
        self.open_selected()
    }
    fn open_doc(&mut self) -> Result<()> {
        let id = self.id().to_owned();
        let Some(mut file) = self.doc().cloned() else {
            return Ok(());
        };
        let path = field(&file, "path").to_owned();
        if file["state"] == "missing" {
            if self.current()["anchor"] == path {
                self.missing_stop();
            } else {
                self.old.sheet(
                    self.old.look.t("上次位置", "Last location"),
                    vec![path],
                    None,
                    None,
                );
            }
            return Ok(());
        }
        file["project"] = json!(id);
        file["kind"] = json!("file");
        file["id"] = if file["file_id"].is_string() {
            file["file_id"].clone()
        } else {
            json!(format!("item:{}", file["item_id"]))
        };
        file["owner"] = self.current()["title"].clone();
        file["next_step"] = self.current()["next_step"].clone();
        let mut file = crate::materials::inspect(self.old.db, &file)?;
        let mut body = String::new();
        if let Some(indexed) = file["file_id"].as_str() {
            let text = ws::excerpt::read(self.old.db, indexed, &path)?.unwrap_or_default();
            if text.chars().nth(2000).is_some() {
                body = text;
            } else {
                file["snippet"] = json!(text);
            }
        }
        ws::remember(self.old.db, &id, "project", &path, "OPEN")?;
        let offsets = ws::workset::reading(self.old.db, &file)?;
        let mut view = View::new(Page::Detail, vec![file]);
        (view.body_scroll, view.scroll) = offsets;
        view.reading = Some(offsets);
        view.reader.body = body;
        self.switch(view);
        Ok(())
    }
    pub(super) fn folder(&mut self) -> Result<()> {
        let id = self.id().to_owned();
        let location = files::project_path(self.old.db, &id)?;
        self.control
            .runner
            .open_path(self.old.db, location, &id, "", "FOLDER")
    }
    pub(super) fn locate(&mut self, original: bool) -> Result<()> {
        let source = &self.view.preview;
        let r = if self.view.page == Page::Search
            && (source.from.is_some() || self.current()["case"] == 1 || source.data.hit.is_some())
        {
            source
                .data
                .paths
                .get(source.index)
                .context("原件位置不可用")?
        } else {
            self.doc().unwrap_or_else(|| self.current())
        }
        .clone();
        ensure!(
            r["state"] != "missing" || self.doc().is_none(),
            "此位置已离线"
        );
        let location = if let Some(n) = r["item_id"].as_i64() {
            files::inventory_path(self.old.db, n, original)?
        } else if r["file_id"].is_string() && r["path"].is_string() && !self.old.demo() {
            let path = field(&r, "path");
            let owner:String=self.old.db.query_row("SELECT a.record_id FROM record_files a JOIN locations l ON a.file_id=l.file_id
                 JOIN records r ON r.id=a.record_id WHERE l.path=? AND l.file_id=? AND l.state='available' ORDER BY r.kind='file' DESC LIMIT 1",
                [path,field(&r,"file_id")],|q|q.get(0)).context("原件已离线")?;
            files::attached_path(self.old.db, &owner, original, path)?
        } else if r["kind"] == "project" && !original {
            return self.folder();
        } else {
            return self.bridge(Command::Open(original));
        };
        let project = if self.view.page == Page::Projects {
            self.id()
        } else {
            field(&r, "project")
        }
        .to_owned();
        self.control
            .runner
            .open_path(self.old.db, location, &project, field(&r, "path"), "OPEN")
    }
}
