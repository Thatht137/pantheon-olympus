use super::*;

impl Deck<'_> {
    pub(super) fn direct(&mut self, a: Action) -> Result<()> {
        let db = self.old.db;
        let id = self.id().to_owned();
        let l = self.old.look;
        match a {
            Action::Page(page) => self.navigate(page)?,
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
                self.open_demo = true;
            }
            Action::Featured => self.legacy_page(Section::Highlights)?,
            Action::Settings => self.legacy_page(Section::Settings)?,
            Action::Access => self.bridge(Command::Handoff)?,
            Action::Help => self.help(),
            Action::Legacy => self.bridge(Command::Palette)?,
            Action::Home => self.navigate(Page::Home)?,
            Action::Back => self.back()?,
            Action::Resume => {
                self.navigate(Page::Home)?;
                self.enter()?;
            }
            Action::FilterFiles => self.find(self.view.query.clone(), !self.view.files_only)?,
            Action::UndoNote => {
                ws::undo_note(db, &self.last_note)?;
                self.last_note.clear();
                self.old.message = l.t("已撤销速记", "Note undone").into();
                self.refresh()?;
            }
            Action::LastNote => self.detail(&self.last_note.clone())?,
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
            Action::ClearHistory => {
                self.modal = Some(Modal::Confirm {
                    title: l.t("清除工作历史", "Clear work history").into(),
                    lines: vec![
                        self.old.name.into(),
                        l.t(
                            "清除停点路径和活动记录。保留项目、速记和原件。",
                            "Remove resume paths and activities. Keep projects, notes and files.",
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
                tx.execute_batch("DELETE FROM activities; DELETE FROM work_context; DELETE FROM settings WHERE key='start_object';")?;
                tx.commit()?;
                self.refresh()?;
            }
            Action::Git => {
                let enabled = self.current()["git_enabled"] == 1;
                ws::project_folder(db, &id)?;
                ws::configure(db, &id, "git_enabled", if enabled { "0" } else { "1" })?;
                if enabled {
                    self.git = Value::Null;
                    self.git_job = None;
                }
                self.git_refresh()?;
                self.refresh()?;
            }
            Action::Folder => self.locate(false)?,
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
        self.load_docs()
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
        let r = if id.starts_with("item:") || id.starts_with("draft:") {
            self.current().clone()
        } else {
            catalog::get_record(self.old.db, id)?
        };
        if !id.starts_with("item:") {
            ws::remember(self.old.db, id, field(&r, "kind"), "", "OPEN")?;
        }
        self.switch(View::new(Page::Detail, vec![r]));
        Ok(())
    }

    pub(super) fn open_selected(&mut self) -> Result<()> {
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
            return self.navigate(PAGES[self.nav]);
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
                        self.old.sheet(
                            self.old.look.t("上次位置", "Last location"),
                            vec![path],
                            None,
                            None,
                        );
                        Ok(())
                    }
                }
                1 => self.manage(control::Op::Tool("editor")),
                2 => self.manage(control::Op::Tool("terminal")),
                3 => self.folder(),
                4 => self.direct(Action::Files),
                5 => self.manage(control::Op::Jobs),
                6 => self.direct(Action::Prompt(Prompt::Next)),
                7 => {
                    self.project_menu();
                    Ok(())
                }
                _ => self.open_doc(),
            };
        }
        if self.view.page == Page::Detail {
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
        file["project"] = json!(id);
        file["kind"] = json!("file");
        file["id"] = json!(format!("item:{}", path));
        ws::remember(self.old.db, &id, "project", &path, "OPEN")?;
        self.switch(View::new(Page::Detail, vec![file]));
        Ok(())
    }
    pub(super) fn folder(&mut self) -> Result<()> {
        let id = self.id();
        files::reveal_project(self.old.db, id)?;
        ws::remember(self.old.db, id, "project", "", "FOLDER")
    }
    pub(super) fn locate(&mut self, original: bool) -> Result<()> {
        let r = self.doc().unwrap_or_else(|| self.current()).clone();
        if let Some(n) = r["item_id"].as_i64() {
            files::open_inventory(self.old.db, n, original)?;
        } else if r["file_id"].is_string() && r["path"].is_string() && !self.old.demo() {
            let path = field(&r, "path");
            let owner:String=self.old.db.query_row("SELECT a.record_id FROM record_files a JOIN locations l ON a.file_id=l.file_id
                 JOIN records r ON r.id=a.record_id WHERE l.path=? AND l.file_id=? AND l.state='available' ORDER BY r.kind='file' DESC LIMIT 1",
                [path,field(&r,"file_id")],|q|q.get(0)).context("原件已离线")?;
            files::open_at(self.old.db, &owner, original, Some(path))?;
        } else if r["kind"] == "project" && !original {
            return self.folder();
        } else {
            return self.bridge(Command::Open(original));
        }
        let project = if self.view.page == Page::Projects {
            self.id()
        } else {
            field(&r, "project")
        };
        if !project.is_empty() {
            ws::remember(self.old.db, project, "project", field(&r, "path"), "OPEN")?;
        }
        Ok(())
    }
}
