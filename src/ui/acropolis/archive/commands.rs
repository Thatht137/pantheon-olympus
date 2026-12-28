use super::*;
use Op::*;

impl Deck<'_> {
    pub(in crate::ui::acropolis) fn confirm(
        &mut self,
        title: &str,
        lines: Vec<String>,
        action: Action,
    ) {
        self.confirm_scroll = 0;
        self.modal = Some(Modal::Confirm {
            title: title.into(),
            lines,
            action,
            yes: false,
        });
    }
    pub(in crate::ui::acropolis) fn archive_menu(&self) -> Vec<(String, Action)> {
        let mut ops: Vec<(&str, Op)> = vec![];
        let v = &self.view;
        match v.page {
            Page::Library => {
                if self.current()["kind"] == "file" {
                    ops.extend([
                        ("原件位置", Locations),
                        ("复制路径", CopyPath),
                        ("关联档案", Link),
                    ]);
                    if self.current()["item_id"].is_null() {
                        ops.extend([
                            ("查看正文", Text),
                            ("提取文字", Extract),
                            ("清除正文缓存", ClearText),
                            ("核对新位置", LocatePath),
                        ]);
                    }
                }
                ops.extend([
                    ("实际目录", Mode(0)),
                    ("收藏 / 项目", Mode(1)),
                    ("收藏 / 年份", Mode(2)),
                    ("收藏 / 类型", Mode(3)),
                ]);
            }
            Page::Museum => {
                if !self.id().is_empty() {
                    ops.extend([
                        ("查看原件", Locations),
                        ("查看项目", Project),
                        ("复制核实摘要", Summary),
                        (
                            if self.current()["collected"] == 1 {
                                "移出材料清单"
                            } else {
                                "加入材料清单"
                            },
                            Collect,
                        ),
                        (
                            if self.current()["featured"] == 1 {
                                "取消代表作"
                            } else {
                                "设为代表作"
                            },
                            Feature,
                        ),
                        ("撤销核实", Reverse),
                    ]);
                }
                ops.push(("预览材料清单", Materials));
            }
            Page::Review => {
                let r = self.current();
                if r["case"] == 1 {
                    if v.shelf.history {
                        ops.push(("恢复到本次", Reopen));
                    } else {
                        ops.extend([
                            ("预览变更", Preview),
                            ("关联已有", LinkExisting),
                            ("作为独立成果", Separate),
                            ("查看来源", Locations),
                        ]);
                        if array(&v.detail, "files").iter().any(|r| r["notice"] == 0) {
                            ops.push((
                                if v.shelf.split {
                                    "恢复附件"
                                } else {
                                    "拆分附件"
                                },
                                Split,
                            ));
                        }
                        ops.extend([
                            ("明天再看", Decide(1)),
                            ("七天后再看", Decide(7)),
                            ("手动恢复", Decide(0)),
                            ("忽略本条", Decide(-1)),
                        ]);
                    }
                } else if r["file_id"].is_string() {
                    ops.extend([("查看位置", Locations), ("核对新位置", LocatePath)]);
                }
                ops.extend([
                    (
                        if v.shelf.history {
                            "本次材料"
                        } else {
                            "历史材料"
                        },
                        History,
                    ),
                    ("撤销上次核实", Reverse),
                    ("MCP 交接", Access),
                ]);
            }
            _ => (),
        }
        ops.into_iter()
            .map(|(n, a)| (n.to_owned(), Action::Archive(a)))
            .collect()
    }
    pub(in crate::ui::acropolis) fn lookup_target(&mut self, word: &str) -> Result<()> {
        let mut records = ws::find(self.old.db, word, false)?;
        records.retain(|r| {
            r["case"] != 1
                && r["suggestion"] != 1
                && if self.view.page == Page::Review {
                    r["kind"] == self.view.detail["kind"]
                } else {
                    r["kind"] != "file"
                }
        });
        ensure!(!records.is_empty(), "没有同类档案");
        let items = records
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let date = r["date_value"].as_str().unwrap_or("");
                (
                    format!(
                        "{}   {date}   {}",
                        title(r),
                        field(r, "id").chars().take(8).collect::<String>()
                    ),
                    Action::Archive(Target(i)),
                )
            })
            .collect();
        self.pending = json!(records);
        self.menu("选择档案", items);
        Ok(())
    }
    pub(in crate::ui::acropolis) fn export_destination(&mut self, value: &str) -> Result<()> {
        ensure!(!value.is_empty(), "请输入绝对路径");
        self.pending["path"] = json!(value);
        self.confirm(
            "导出清单",
            vec![value.into(), field(&self.pending, "text").into()],
            Action::Archive(Write),
        );
        Ok(())
    }
    pub(in crate::ui::acropolis) fn archive_op(&mut self, op: Op) -> Result<()> {
        let db = self.old.db;
        let id = self.id().to_owned();
        let v = &self.view;
        match op {
            More => {
                let items = self.archive_menu();
                self.menu(v.page.name(self.old.look), items);
            }
            Mode(mode) => {
                let mut next = View::new(Page::Library, vec![]);
                next.shelf.mode = mode;
                Self::load_library(db, &mut next)?;
                self.switch(next);
                self.archive_detail()?;
            }
            LocatePath => self.form(Prompt::LocatePath),
            AcceptPath => {
                files::accept_location(db, &self.pending)?;
                self.reload_archive()?;
                self.old.message = "位置已记录".into();
            }
            CopyPath => {
                let p = field(&v.detail, "path");
                ensure!(!p.is_empty(), "没有路径");
                super::super::clipboard::copy(p)?;
                self.old.message = "已复制路径".into();
            }
            Locations => {
                let entries = array(&v.detail, "files");
                if entries.is_empty() {
                    if v.detail["item_id"].is_number() {
                        return self.locate(false);
                    }
                    if v.detail["originals"].as_u64().is_some_and(|x| x > 0) {
                        return self.direct(Action::Files);
                    }
                    anyhow::bail!("没有可用原件")
                }
                let items = entries
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let name = path(field(f, "path"), 68);
                        (
                            format!("{}  {name}", field(f, "state")),
                            Action::Archive(Choose(i)),
                        )
                    })
                    .collect();
                self.menu("原件位置", items);
            }
            Choose(i) => {
                let file = &v.detail["files"][i];
                let mut selected = file.clone();
                ensure!(!field(file, "path").is_empty(), "此处没有原件");
                let fid = if field(file, "file_id").is_empty() {
                    field(file, "id")
                } else {
                    field(file, "file_id")
                };
                selected["id"] = json!(fid);
                selected["file_id"] = json!(fid);
                selected["kind"] = json!("file");
                if selected["title"].is_null() {
                    selected["title"] = json!(std::path::Path::new(field(&selected, "path"))
                        .file_name()
                        .and_then(|s| s.to_str()));
                }
                let full = mat::inspect(db, &selected)?;
                let mut next = View::new(Page::Detail, vec![full]);
                next.zone = Zone::Main;
                self.switch(next);
            }
            Link | LinkExisting => self.form(Prompt::Associate),
            Target(i) => {
                let target = self.pending[i].clone();
                let key = field(&target, "id");
                if v.page == Page::Review {
                    self.view.detail = mat::check(db, &id, Some(key))?;
                    self.view.shelf.marks.clear();
                    self.view.side = 0;
                } else {
                    self.pending = json!({"target":target,"source":v.detail});
                    self.confirm(
                        "关联档案",
                        vec![
                            title(&self.pending["source"]).into(),
                            title(&self.pending["target"]).into(),
                            field(&self.pending["source"], "path").into(),
                            "档案 1    原件改动 0".into(),
                        ],
                        Action::Archive(ConfirmLink),
                    );
                }
            }
            ConfirmLink => {
                mat::link_file(
                    db,
                    field(&self.pending["target"], "id"),
                    &self.pending["source"],
                )?;
                self.archive_detail()?;
                self.old.message = "已关联".into();
            }
            Extract => self.bridge(Command::Ocr)?,
            Text => self.bridge(Command::Text(false))?,
            ClearText => self.bridge(Command::Text(true))?,
            Present => {
                ws::remember(db, &id, "museum", "", "OPEN")?;
                self.view.shelf.expanded = true;
                self.view.zone = Zone::Main;
            }
            Feature => {
                mat::feature(db, &id)?;
                self.reload_archive()?;
            }
            Collect => {
                mat::collect(db, &id)?;
                self.reload_archive()?;
            }
            Summary => {
                let text = mat::summary(db, &id)?;
                super::super::clipboard::copy(&text)?;
                self.old.message = "已复制摘要".into();
            }
            Project => {
                let rows = array(&v.detail, "neighbors");
                let r = rows
                    .iter()
                    .find(|r| r["kind"] == "project")
                    .context("未关联项目")?;
                let pid = field(r, "id").to_owned();
                self.project_page(&pid)?;
            }
            Materials => {
                let text = mat::export_text(db)?;
                self.pending = json!({"text":text});
                self.confirm("选择导出位置", vec![text], Action::Archive(Export));
            }
            Export => self.form(Prompt::Destination),
            Write => {
                mat::write_export(
                    db,
                    field(&self.pending, "text"),
                    std::path::Path::new(field(&self.pending, "path")),
                )?;
                self.old.message = "清单已导出".into();
            }
            Toggle(i) => {
                let Some(r) = items(&self.view.detail).get(i) else {
                    return Ok(());
                };
                self.view.side = i;
                self.view.zone = Zone::Main;
                if r["conflict"] == true || r["same"] == true {
                    self.old.message = "此项不覆盖".into();
                } else if !self.view.shelf.marks.remove(&i) {
                    self.view.shelf.marks.insert(i);
                }
            }
            Split => self.view.shelf.split = !v.shelf.split,
            Separate => {
                self.view.detail = mat::check(db, &id, Some(""))?;
                self.view.shelf.marks.clear();
            }
            History => {
                self.view.shelf.history = !v.shelf.history;
                self.view.pos = 0;
                self.reload_archive()?;
            }
            Decide(_) | Reopen => {
                let n = match op {
                    Decide(n) => n,
                    _ => -2,
                };
                let state = if n == -2 {
                    "open"
                } else if n < 0 {
                    "ignored"
                } else {
                    "deferred"
                };
                mat::decision(db, &v.detail, state, n.max(0))?;
                self.reload_archive()?;
                self.view.zone = Zone::Nav;
            }
            Access => self.old.command(Command::Handoff)?,
            Preview => {
                ensure!(!v.shelf.marks.is_empty(), "请选择字段");
                let target = field(&v.detail["before"], "title");
                let name = if target.is_empty() {
                    format!("新建  {}", title(&v.detail))
                } else {
                    format!("关联  {target}")
                };
                let mut lines = vec![
                    name,
                    field(&v.detail, "locator").into(),
                    field(&v.detail, "snippet").into(),
                    String::new(),
                ];
                for (i, r) in items(&v.detail).iter().enumerate() {
                    let target = if r["conflict"] == true {
                        "冲突"
                    } else if v.shelf.marks.contains(&i) {
                        "新增"
                    } else {
                        "不变"
                    };
                    lines.push(format!(
                        "{target}   {}   {}   {}",
                        mat::label(field(r, "field")),
                        field(r, "current"),
                        field(r, "proposed")
                    ));
                }
                for file in array(&v.detail, "files") {
                    if !v.shelf.split || file["notice"] == 1 {
                        lines.push(field(file, "path").into());
                    }
                }
                lines.push(format!(
                    "档案 1    字段 {}    原件改动 0",
                    v.shelf.marks.len()
                ));
                self.pending =
                    json!({"plan":v.detail,"selected":v.shelf.marks,"attachments":!v.shelf.split});
                self.confirm(
                    &format!("核实 {} 项", v.shelf.marks.len()),
                    lines,
                    Action::Archive(Apply),
                );
            }
            Apply => {
                let marks = serde_json::from_value::<Vec<usize>>(self.pending["selected"].clone())?;
                let target = mat::apply(
                    db,
                    &self.pending["plan"],
                    &marks,
                    self.pending["attachments"] == true,
                )?;
                self.refresh()?;
                self.old.message = "核实已保存".into();
                self.view.zone = Zone::Nav;
                self.view.shelf.marks.clear();
                self.archive_page(Page::Museum, Some(&target))?;
            }
            Reverse => {
                let plan = mat::reverse(db, (v.page == Page::Museum).then_some(&id))?;
                let mut lines = vec![title(&plan["applied"]).into()];
                for diff in array(&plan, "changed") {
                    lines.push(format!(
                        "{}  核实时  {}",
                        field(diff, "field"),
                        diff["then"]
                    ));
                    lines.push(format!("现在  {}", diff["now"]));
                }
                if !array(&plan, "changed").is_empty() {
                    self.old.sheet("另有修改", lines, None, None);
                    return Ok(());
                }
                for fact in array(&plan["applied"], "facts") {
                    if array(&plan["delta"], "evidence").contains(&fact["id"]) {
                        lines.push(format!(
                            "撤回  {}  {}",
                            mat::label(field(fact, "field")),
                            field(fact, "value")
                        ));
                    }
                }
                if plan["delta"]["created"] == true {
                    lines.push("撤回本次新增档案".into());
                }
                lines.push(format!(
                    "撤回关联 {}    原件改动 0",
                    array(&plan["delta"], "files").len()
                ));
                self.pending = plan;
                self.confirm("撤销核实", lines, Action::Archive(Undo));
            }
            Undo => {
                mat::undo(db, &self.pending)?;
                self.refresh()?;
                self.old.message = "已撤销核实".into();
            }
            See(i) => {
                let next = field(&v.detail["links"][i], "id").to_owned();
                self.detail(&next)?;
            }
        }
        Ok(())
    }
}
