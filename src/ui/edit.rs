use super::{
    action::{Command, Confirm, Input, Overlay},
    editor::Editor,
    view::{kind_icon, show_field, tail},
    work::{array, field, App, Focus, Section, Task},
};
use crate::{catalog, files};
use anyhow::{ensure, Result};
use serde_json::{json, Value};
use std::path::Path;

impl App<'_> {
    pub fn prompt(&mut self, action: Input) {
        use Input::*;
        let l = self.look;
        let path = l.t(
            "逐个添加。确认前仅统计范围。",
            "One directory at a time. Preview before adding.",
        );
        let (title, hint, initial) = match &action {
            Query => (l.t("搜索", "Search"), "", self.query.as_str()),
            DeskSearch => (
                l.t("搜索", "Search"),
                "",
                self.desk
                    .as_ref()
                    .map(|d| d.query.as_str())
                    .unwrap_or_default(),
            ),
            Snapshot => (
                l.t("Prometheus 快照", "Prometheus snapshot"),
                l.t("SQLite 绝对路径", "Absolute SQLite path"),
                "",
            ),
            Provider => (
                l.t("本机模型", "Local model"),
                l.t(
                    "名称  端口    例  qwen2.5:0.5b 11434",
                    "Model  port    e.g. qwen2.5:0.5b 11434",
                ),
                self.provider.as_str(),
            ),
            ModelQuestion => (
                l.t("本机提问", "Ask local model"),
                field(&self.record, "title"),
                "",
            ),
            Question => (
                l.t("提问", "Ask"),
                "",
                if self.demo() {
                    "我有哪些国奖"
                } else {
                    ""
                },
            ),
            Register => (l.t("登记项目目录", "Register project directory"), path, ""),
            Root => (l.t("添加索引根目录", "Add an index root"), path, ""),
            Target(src) => (
                l.t("原件目标路径", "Destination path"),
                l.t(
                    "仅限同卷，目标文件不得已存在",
                    "Same volume only. No overwrite.",
                ),
                src.as_str(),
            ),
            New(kind) => (l.t("新档案标题", "New record title"), kind.as_str(), ""),
            Title => (
                l.t("修改档案标题", "Edit title"),
                l.t(
                    "仅改库内标题，保留原文件名。",
                    "Metadata only. Original filename stays unchanged.",
                ),
                field(&self.record, "title"),
            ),
            Summary => (
                l.t("编辑摘要", "Edit summary"),
                "",
                field(&self.record, "summary"),
            ),
            Alias => (l.t("添加别名", "Add alias"), "", ""),
            Tag => (l.t("添加标签", "Add tag"), "", ""),
            Event => (l.t("事件名称", "Event name"), "", ""),
            Date(_) => (
                l.t("事件日期", "Event date"),
                l.t(
                    "YYYY 或 YYYY-MM-DD，留空表示未知。",
                    "YYYY or YYYY-MM-DD. Leave empty for unknown.",
                ),
                "",
            ),
            Relation(_) => (
                l.t("关联名称", "Relation"),
                l.t("当前档案 → 目标档案", "Current → target"),
                "",
            ),
            Field => (l.t("证据字段", "Evidence field"), "", ""),
            Value(name) => (l.t("字段值", "Field value"), name.as_str(), ""),
            Locator(_) => (
                l.t("来源位置", "Locator"),
                l.t(
                    "页码、段落或图像区域，可留空",
                    "Page, paragraph or image region. Optional.",
                ),
                "",
            ),
        };
        self.overlay = Overlay::Input {
            title: title.into(),
            hint: hint.into(),
            editor: Editor::new(initial),
            action,
        };
    }

    fn save(&mut self, action: &str, data: Value) -> Result<()> {
        let id = self.id().to_owned();
        let result = catalog::edit(self.db, action, &data)?;
        let selected = if action == "create" {
            self.section = Section::Home;
            self.stats()?;
            self.nav = 0;
            self.query.clear();
            field(&result, "id")
        } else {
            &id
        };
        self.message = self.look.t("已保存", "Saved").into();
        self.focus = Focus::Results;
        self.refresh(selected)
    }

    fn answer(&mut self, q: &str) -> Result<()> {
        let data = catalog::ask(self.db, q)?;
        let l = self.look;
        let scope = &data["scope"];
        let mut lines = vec![field(scope, "range").to_owned()];
        if scope["unindexed"] != 0 {
            lines.push(format!(
                "{}  {}",
                l.t("正文未索引", "Unindexed"),
                scope["unindexed"]
            ));
        }
        if scope["failed"] != 0 {
            lines.push(format!(
                "{}  {}",
                l.t("提取失败", "Failed"),
                scope["failed"]
            ));
            for source in array(scope, "failed_paths") {
                let path = field(source, "path");
                if !path.is_empty() {
                    lines.push(format!("  {path}"));
                }
            }
        }
        if array(&data, "verified").is_empty() && array(&data, "pending").is_empty() {
            lines.push(field(&data, "message").into());
        }
        for root in array(scope, "unscanned") {
            lines.push(format!(
                "{}  [{}] {}",
                l.t("未扫描", "Unscanned"),
                field(root, "state"),
                field(root, "path")
            ));
        }
        let mut links = vec![];
        for (key, label) in [
            ("verified", l.t("已核实", "Verified")),
            ("pending", l.t("待核实", "Pending")),
        ] {
            let rows = array(&data, key);
            if rows.is_empty() {
                continue;
            }
            lines.push(String::new());
            lines.push(format!("{}    {}", label, rows.len()));
            for row in rows {
                links.push((
                    format!("[{label}] {}", self.title(row)),
                    Command::Jump(field(row, "id").into()),
                ));
                lines.push(self.title(row));
                for c in array(row, "citations") {
                    lines.push(format!(
                        "  {}  {}    {}  {}  {}",
                        show_field(l, c, "field"),
                        field(c, "value"),
                        show_field(l, c, "origin"),
                        show_field(l, c, "review_state"),
                        field(c, "locator")
                    ));
                }
            }
        }
        if !array(&data, "gaps").is_empty() {
            lines.push(String::new());
            lines.push(l.t("材料缺口", "Missing sources").into());
        }
        for gap in array(&data, "gaps") {
            lines.push(gap.as_str().unwrap_or_default().to_owned());
        }
        self.sheet(l.t("引用检索", "Offline answers"), lines, None, None);
        if let Overlay::Sheet(sheet) = &mut self.overlay {
            sheet.links = links;
        }
        Ok(())
    }

    fn file_choices(&self) -> Result<Vec<(String, String)>> {
        let hits = catalog::view(self.db, "tree", "type:file", None)?;
        let mut items = Vec::new();
        for r in hits.as_array().into_iter().flatten() {
            let id = field(r, "id");
            let path = field(r, "path");
            let title = field(r, "title");
            let label = if path.is_empty() {
                format!("{title}  {}", tail(id, 9))
            } else if path.rsplit(['/', '\\']).next() == Some(title) {
                tail(path, 62)
            } else {
                format!("{title}  {}", tail(path, 38))
            };
            items.push((label, id.to_owned()));
        }
        Ok(items)
    }

    pub fn submit(&mut self, input: Input, text: String) -> Result<()> {
        let l = self.look;
        if text.is_empty()
            && !matches!(
                input,
                Input::Query
                    | Input::DeskSearch
                    | Input::Summary
                    | Input::Date(_)
                    | Input::Locator(_)
            )
        {
            self.message = l.t("已取消", "Cancelled").into();
            return Ok(());
        }
        let id = self.id().to_owned();
        match input{
            Input::Query=>self.search(text)?,
            Input::DeskSearch=>self.desk_search(text)?,
            Input::Provider=>{self.provider=text;self.prompt(Input::ModelQuestion);}
            Input::ModelQuestion=>self.plan_question(text)?,
            Input::Snapshot=>{
                let path=Path::new(&text);
                ensure!(path.is_absolute(),"请使用快照绝对路径");
                self.sheet(l.t("只读连接","Read-only snapshot"),vec![format!("Prometheus    {}",self.name),text.clone()],Some(Confirm::Snapshot(path.to_path_buf())),None);
            }
            Input::Question=>self.answer(&text)?,
            Input::Register=>self.start(Task::Register(text))?,
            Input::Root=>self.start(Task::Root(text))?,
            Input::Target(source)=>{
                let plan=files::preview_move(self.db,Path::new(&source),Path::new(&text))?;
                self.move_sheet(plan);
            }
            Input::New(kind)=>self.save("create",json!({"kind":kind,"title":text}))?,
            Input::Title=>self.save("update",json!({"id":id,"title":text}))?,
            Input::Summary=>self.save("update",json!({"id":id,"summary":text}))?,
            Input::Tag=>self.save("tag",json!({"record_id":id,"tag":text}))?,
            Input::Alias=>self.save("alias",json!({"record_id":id,"alias":text}))?,
            Input::Event=>self.prompt(Input::Date(text)),
            Input::Date(k)=>self.save("event",json!({"record_id":id,"kind":k,"date_value":if text.is_empty(){"unknown"}else{&text}}))?,
            Input::Relation(target)=>self.save("link",json!({"from_id":id,"relation":text,"to_id":target,"confirmed":true}))?,
            Input::Field=>self.prompt(Input::Value(text)),
            Input::Value(name)=>{
                let mut items=vec![(
                    l.t("手工记录","Manual entry").into(),
                    Command::EvidenceFile(name.clone(),text.clone(),None)
                )];
                for (label,file) in self.file_choices()?{
                    items.push((label,Command::EvidenceFile(name.clone(),text.clone(),Some(file))));
                }
                self.menu(l.t("选择来源","Select source"),items,true,None);
            }
            Input::Locator(mut data)=>{
                data["locator"]=json!(text);
                self.menu(l.t("核实状态","Review status"),vec![
                    (l.t("待核实","Pending").into(),Command::Review(data.clone(),false)),
                    (l.t("已人工核实","Manually verified").into(),Command::Review(data,true))
                ],false,None)
            }
        }
        Ok(())
    }

    pub fn edit_command(&mut self, cmd: Command) -> Result<()> {
        use Command::*;
        let l = self.look;
        let id = self.id().to_owned();
        match cmd {
            Register => self.prompt(Input::Register),
            Root => self.prompt(Input::Root),
            Remove => {
                self.stats()?;
                let items = self
                    .roots
                    .iter()
                    .map(|(id, path)| (path.clone(), RemoveId(id.clone(), path.clone())))
                    .collect();
                self.menu(l.t("移除索引", "Remove index"), items, false, None);
            }
            RemoveId(root, path) => self.sheet(
                l.t("移除索引", "Remove index"),
                vec![
                    path,
                    l.t(
                        "移除该目录的索引。失去全部来源的引用只保留摘要与字段，原件和已有备份保留。",
                        "Remove this directory's index. Orphaned citations keep only their summaries and fields. Originals and backups remain.",
                    )
                    .into(),
                ],
                Some(Confirm::Remove(root)),
                None,
            ),
            Undo => {
                let mut stmt=self.db.prepare("SELECT id,payload FROM operations WHERE kind='move' AND state='done' ORDER BY created_at DESC")?;
                let rows =
                    stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
                let mut items = Vec::new();
                for row in rows {
                    let (id, payload) = row?;
                    let plan: Value = serde_json::from_str(&payload)?;
                    items.push((
                        format!("{} → {}", field(&plan, "target"), field(&plan, "source")),
                        UndoId(id),
                    ));
                }
                self.menu(
                    l.t("撤销文件操作", "Undo file operation"),
                    items,
                    false,
                    None,
                );
            }
            UndoId(op) => self.move_sheet(files::preview_undo(self.db, &op)?),
            New => {
                let entries = [
                    ("project", l.t("项目", "Project")),
                    ("idea", l.t("灵感", "Idea")),
                    ("award", l.t("奖项", "Award")),
                    ("paper", l.t("论文", "Paper")),
                    ("experience", l.t("经历", "Experience")),
                    ("note", l.t("笔记", "Note")),
                    ("achievement", l.t("成果", "Achievement")),
                    ("experiment", l.t("实验", "Experiment")),
                    ("discovery", l.t("发现", "Discovery")),
                ];
                let items = entries
                    .into_iter()
                    .map(|(k, label)| {
                        (
                            format!("{} {label}", kind_icon(k)),
                            Write(Input::New(k.into())),
                        )
                    })
                    .collect();
                self.menu(l.t("新建档案", "New record"), items, false, None);
            }
            Write(input) => self.prompt(input),
            _ if id.is_empty() => {
                self.message = l.t("请先选择档案。", "Select a record first.").into()
            }
            Move => {
                let mut items: Vec<_> = array(&self.record, "files")
                    .iter()
                    .filter(|r| field(r, "state") == "available")
                    .map(|r| {
                        let path = field(r, "path");
                        (path.to_owned(), Write(Input::Target(path.to_owned())))
                    })
                    .collect();
                if items.len() == 1 {
                    self.prompt(Input::Target(items.remove(0).0));
                } else {
                    self.menu(
                        l.t("选择要移动的原件", "Select original to move"),
                        items,
                        false,
                        None,
                    );
                }
            }
            Title => self.prompt(Input::Title),
            Summary => self.prompt(Input::Summary),
            Tag => self.prompt(Input::Tag),
            Alias => self.prompt(Input::Alias),
            Event => self.prompt(Input::Event),
            Evidence => self.prompt(Input::Field),
            EvidenceFile(name, value, file) => {
                let data = json!({"record_id":id,"field":name,"value":value,"origin":"manual","file_id":file});
                self.prompt(Input::Locator(data));
            }
            Review(mut data, verified) => {
                data["review_state"] = json!(if verified { "verified" } else { "pending" });
                self.save("evidence", data)?;
            }
            Attach => {
                let items = self
                    .file_choices()?
                    .into_iter()
                    .map(|(label, id)| (label, AttachId(id)))
                    .collect();
                self.menu(
                    l.t("关联已索引文件", "Attach indexed file"),
                    items,
                    true,
                    None,
                );
            }
            AttachId(file) => self.save("attach", json!({"record_id":id,"file_id":file}))?,
            Link => {
                let hits = catalog::search(self.db, "")?;
                let mut counts = std::collections::HashMap::new();
                for r in hits
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| field(r, "id") != id)
                {
                    *counts
                        .entry((field(r, "kind"), field(r, "title")))
                        .or_insert(0) += 1;
                }
                let items = hits
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| field(r, "id") != id)
                    .map(|r| {
                        let mut label = format!(
                            "{} {}   {}",
                            kind_icon(field(r, "kind")),
                            show_field(l, r, "kind"),
                            self.title(r)
                        );
                        if counts[&(field(r, "kind"), field(r, "title"))] > 1 {
                            label.push_str(&format!("  {}", tail(field(r, "id"), 9)));
                        }
                        (label, Write(Input::Relation(field(r, "id").into())))
                    })
                    .collect();
                self.menu(l.t("选择关联目标", "Link to record"), items, true, None);
            }
            Status => {
                let states = [
                    ("incubating", "孵化"),
                    ("planned", "立项"),
                    ("active", "活跃"),
                    ("paused", "搁置"),
                    ("completed", "完成"),
                    ("archived", "归档"),
                ];
                let items = states
                    .into_iter()
                    .map(|(s, zh)| (l.t(zh, s).into(), SetStatus(s.into())))
                    .collect();
                self.menu(l.t("修改状态", "Change status"), items, false, None);
            }
            SetStatus(status) => self.save("update", json!({"id":id,"status":status}))?,
            _ => {}
        }
        Ok(())
    }

    pub fn scope(&mut self, task: Task, previews: &Value) {
        let l = self.look;
        let (label, action) = match task {
            Task::Register(p) => (
                l.t("登记项目及索引根目录", "Register project and root"),
                Confirm::Register(p),
            ),
            Task::Root(p) => (l.t("添加索引根目录", "Add root"), Confirm::Root(p)),
            Task::Scope => (
                l.t("开始只读扫描", "Start read-only scan"),
                Confirm::Scan(self.roots.clone()),
            ),
            Task::Scan => return,
        };
        let mut lines = vec![l
            .t(
                "排除凭据、版本库内部、缓存、数据库、工作区及链接。",
                "Skip credentials, VCS internals, caches, databases, workspaces and links.",
            )
            .into()];
        lines.push(
            l.t(
                "跳过离线占位文件和 .olympusignore 目录。",
                "Skip offline placeholders and .olympusignore directories.",
            )
            .into(),
        );
        if matches!(action, Confirm::Register(_)) {
            lines.push(
                l.t(
                    "只清点文件名、大小和时间，窗口开启时更新。",
                    "Track file names, sizes and times while Olympus is open.",
                )
                .into(),
            );
        } else if matches!(action, Confirm::Scan(_)) {
            lines.push(l.t("核对文件内容并索引 1 MiB 内的 UTF-8 文本。OCR 与 Git 单独授权。","Hash files and index UTF-8 text up to 1 MiB. OCR and Git need separate approval.").into());
        }
        for p in previews.as_array().into_iter().flatten() {
            lines.push(String::new());
            lines.push(field(p, "path").into());
            if matches!(action, Confirm::Register(_)) {
                lines.push(format!("{}  {}", l.t("项目", "Project"), field(p, "name")));
                for other in array(p, "projects") {
                    let relation = match field(other, "relation") {
                        "parent" => l.t("上级项目", "Parent"),
                        "child" => l.t("独立子项目", "Nested project"),
                        _ => l.t("已登记", "Already registered"),
                    };
                    lines.push(format!(
                        "{relation}  {}    {}",
                        field(other, "title"),
                        field(other, "path")
                    ));
                }
            }
            if p["unavailable"] == true {
                lines.push(
                    l.t(
                        "暂时不可用，无法估算规模。",
                        "Unavailable. Size cannot be estimated.",
                    )
                    .into(),
                );
                continue;
            }
            lines.push(format!(
                "{} {}    {} B    {} {}    {} {}",
                l.t("预计文件", "Est. files"),
                p["files"],
                p["bytes"],
                l.t("排除", "Excluded"),
                p["excluded"],
                l.t("异常", "Issues"),
                p["errors"]
            ));
        }
        self.sheet(label, lines, Some(action), None);
    }

    fn move_sheet(&mut self, plan: Value) {
        let l = self.look;
        let title = if field(&plan, "kind") == "undo" {
            l.t("撤销预览", "Undo preview")
        } else {
            l.t("原件移动预览", "Move original")
        };
        let conflict = plan["conflict"].as_bool() != Some(false);
        let lines = vec![
            format!(
                "{} {}    {} {}",
                l.t("影响文件", "Files affected"),
                plan["count"],
                l.t("冲突", "Conflict"),
                if conflict {
                    l.t("冲突，禁止覆盖", "Conflict. Blocked.")
                } else {
                    l.t("无", "None")
                }
            ),
            String::new(),
            l.t("原路径", "From").into(),
            field(&plan, "source").into(),
            l.t("目标路径", "To").into(),
            field(&plan, "target").into(),
        ];
        self.sheet(
            title,
            lines,
            (!conflict).then_some(Confirm::Move(plan)),
            None,
        );
    }

    pub fn confirm(&mut self, action: Confirm) -> Result<()> {
        let l = self.look;
        ensure!(
            !self.demo() && !self.busy(),
            "{}",
            l.t("当前不可执行。", "Action unavailable.")
        );
        let mut id = self.id().to_owned();
        match action {
            Confirm::Share(plan) => {
                crate::harness::approve(self.db, &plan)?;
                if let Some(desk) = self.desk.as_mut() {
                    desk.clear_marks();
                }
                self.message = l.t("等待领取", "Ready").into();
                return Ok(());
            }
            Confirm::Revoke(token) => {
                crate::harness::revoke(self.db, &token)?;
                self.message = l.t("已移出", "Removed").into();
                return Ok(());
            }
            Confirm::Draft(plan, accept) => {
                ensure!(plan["id"] == id, "分组已变化");
                id = crate::catalog::drafts::decide(self.db, &plan, accept)?.unwrap_or_default();
                self.message = if accept {
                    l.t("已采纳", "Accepted")
                } else {
                    l.t("已放弃", "Dismissed")
                }
                .into();
            }
            Confirm::Proposal(plan) => {
                crate::harness::apply(self.db, &plan)?;
                self.message = l.t("已采纳", "Accepted").into();
                if let Some(desk) = self.desk.as_mut() {
                    desk.refresh(self.db, self.name)?;
                }
            }
            Confirm::Access(record, ask) => {
                ensure!(record == id, "档案选择已变化");
                crate::model::set_access(self.db, &id, true)?;
                self.refresh(&id)?;
                if ask {
                    self.prompt(Input::Provider);
                } else {
                    self.message = l.t("逐次询问", "Ask each time").into();
                }
                return Ok(());
            }
            Confirm::Ocr(preview) => {
                preview.apply(self.db)?;
                self.message = l.t("已加入正文索引", "Text indexed").into();
            }
            Confirm::Model(plan) => return self.work_on(super::assist::Request::Model(*plan)),
            Confirm::Snapshot(path) => return self.work_on(super::assist::Request::Snapshot(path)),
            Confirm::ClearText(data) => {
                files::extract::clear(self.db, &data)?;
                self.message = l.t("已清除正文缓存", "Text cache cleared").into();
            }
            Confirm::Register(path) => {
                let data = crate::register_path(self.db, Path::new(&path), None, true)?;
                let auto = files::inventory::watch::enabled(self.db)?;
                self.message = if data["metadata"] != true {
                    l.t(
                        "已登记，沿用现有清点范围",
                        "Registered. Existing inventory scope retained.",
                    )
                } else if auto {
                    if self.db.path().is_some_and(|p| !p.is_empty()) {
                        self.sync_files()?;
                    }
                    l.t("已登记", "Registered")
                } else {
                    l.t("已登记，手动更新", "Registered. Manual updates.")
                }
                .into();
                self.section = Section::Home;
                self.nav = 0;
                self.query.clear();
                self.focus = Focus::Results;
                id = field(&data, "id").to_owned();
            }
            Confirm::Root(path) => {
                files::add_root(self.db, Path::new(&path), None)?;
                self.message = l
                    .t("已添加目录。按 s 扫描。", "Root added. Press s to scan.")
                    .into();
            }
            Confirm::Scan(expected) => {
                self.stats()?;
                ensure!(
                    self.roots == expected,
                    "{}",
                    l.t(
                        "目录清单已变化，请重新预览。",
                        "Root list changed. Preview again."
                    )
                );
                return self.start(Task::Scan);
            }
            Confirm::Remove(root) => {
                files::remove_root(self.db, &root)?;
                self.message = l
                    .t("已移除索引，原件保留。", "Index removed. Originals kept.")
                    .into();
            }
            Confirm::Move(plan) => {
                files::execute(self.db, &plan)?;
                self.message = l.t("文件操作已完成。", "File operation completed.").into();
            }
        }
        self.stats()?;
        if self.section != Section::Settings {
            self.refresh(&id)?;
        }
        Ok(())
    }
}
