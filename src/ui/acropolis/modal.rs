use super::{layout::*, *};

impl Prompt {
    fn title(self, l: Look) -> &'static str {
        match self {
            Self::Note => l.t("速记", "Quick note"),
            Self::Query => l.t("全库查找", "Search workspace"),
            Self::Document => l.t("查找项目文件", "Find project file"),
            Self::Filter => l.t("当前页", "Filter page"),
            Self::Next => l.t("记录停点", "Next step"),
            Self::Goal => l.t("当前目标", "Goal"),
            Self::Keyword => l.t("同义词  词语 = 别名", "Synonym  word = alias"),
            Self::Recall(input) => input.title(l),
            Self::Manage(i) => i.title(l),
            Self::LocatePath => l.t("核对位置", "Check new location"),
            Self::Destination => l.t("导出到", "Export to"),
            Self::Associate => l.t("关联档案", "Link record"),
        }
    }
}

fn terms(a: Action) -> &'static str {
    match a {
        Action::Page(p) | Action::Lens(p) => p.name(Look::new(false, false)),
        Action::Note => "速记 quick note capture",
        Action::NoteSource => "回到速记来源 note source origin",
        Action::Prompt(Prompt::Query) => "全库查找 搜索 search workspace find",
        Action::Prompt(Prompt::Document) => "查找项目文件 工作集 find project file workset",
        Action::Prompt(Prompt::Next) => "记录停点 next step",
        Action::Prompt(Prompt::Goal) => "编辑目标 set goal",
        Action::Prompt(Prompt::Keyword) => "同义词 synonym",
        Action::Resume => "恢复上次工作 继续 resume work",
        Action::Back => "返回上一个对象 back previous",
        Action::PreviousProject => "上一个项目 切换项目 previous project last project switch",
        Action::Favorite(0) => "常用 工作集 固定 favorite pin file workset",
        Action::Choose => "切换工作区 switch workspace",
        Action::Register => "登记项目 register project",
        Action::Access => "交接 mcp handoff",
        Action::Startup => "设为下次入口 start here",
        Action::Pin => "置顶 toggle pin",
        Action::Changes => "自上次以来 since last visit",
        Action::Help => "帮助 快捷键 shortcuts",
        Action::Settings => "设置 settings",
        Action::Home => "返回总览 overview",
        Action::Legacy => "档案命令 archive commands",
        Action::About => "关于 about",
        _ => "",
    }
}

fn filtered(
    items: &[(String, Action)],
    query: &str,
    synonyms: &std::collections::HashMap<String, String>,
) -> Vec<usize> {
    if query.is_empty() {
        return (0..items.len()).collect();
    }
    let words = query.to_lowercase();
    items
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            let name = format!("{} {:?} {}", entry.0, entry.1, terms(entry.1)).to_lowercase();
            words.split_whitespace().all(|word| {
                name.contains(word)
                    || synonyms
                        .get(word)
                        .is_some_and(|v| !v.is_empty() && name.contains(v))
            })
        })
        .map(|(n, _)| n)
        .collect()
}

impl Deck<'_> {
    pub(super) fn form(&mut self, prompt: Prompt) {
        let initial;
        let text = match prompt {
            Prompt::Manage(input) => {
                initial = self.task_field(input);
                &initial
            }
            Prompt::Recall(input) => input.original(self.current()),
            Prompt::Note => &self.draft,
            Prompt::Query | Prompt::Filter => &self.view.query,
            Prompt::Next => field(self.current(), "next_step"),
            Prompt::Goal => field(self.current(), "goal"),
            Prompt::Document
            | Prompt::Keyword
            | Prompt::Associate
            | Prompt::Destination
            | Prompt::LocatePath => "",
        };
        self.modal = Some(Modal::Form {
            prompt,
            editor: Editor::new(text),
            source: true,
        });
    }
    pub(super) fn menu(&mut self, title: &str, items: Vec<(String, Action)>) {
        self.modal = Some(Modal::Menu {
            title: title.into(),
            items,
            filter: Editor::default(),
            pos: 0,
        })
    }

    pub(super) fn help(&mut self) {
        let l = self.old.look;
        let mut lines = vec![
            l.t("Ctrl+K   全库查找", "Ctrl+K   Search workspace"),
            l.t(
                "Ctrl+N   速记    Tab  切换来源",
                "Ctrl+N   Note    Tab  Include source",
            ),
            l.t("Ctrl+Z   撤销速记", "Ctrl+Z   Undo note"),
            l.t("Ctrl+P   命令面板", "Ctrl+P   Commands"),
            l.t(
                "1 2 3    导航   主区   详情",
                "1 2 3    Navigation   Main   Detail",
            ),
            l.t("Tab      切区    Esc  返回", "Tab      Focus    Esc  Back"),
            l.t(
                "↑↓ j k   选择    Enter  进入",
                "↑↓ j k   Select    Enter  Open",
            ),
            l.t(
                "F2  视角    F3  主题    F4  工具",
                "F2  View    F3  Theme    F4  Tools",
            ),
            l.t(
                "F5  文件    F6  自上次以来",
                "F5  Files    F6  Since last visit",
            ),
            l.t(
                "F6   r  合并更新    a  历史    m  标记    g  交接",
                "F6   r  Merge    a  History    m  Mark    g  Handoff",
            ),
            l.t(
                "o  定位    O  打开    f  原件",
                "o  Locate    O  Open    f  Files",
            ),
            l.t(
                "r  登记    s  扫描    x  取消",
                "r  Register    s  Scan    x  Cancel",
            ),
            l.t(
                "n  新建    e  标题    t  标签    a  别名",
                "n  New    e  Title    t  Tag    a  Alias",
            ),
            l.t(
                "l  关联    p  路径    m  移动    u  撤销",
                "l  Links    p  Path    m  Move    u  Undo",
            ),
            l.t(
                "c  识别    v  正文    i  提问    I  模型    g  审核",
                "c  OCR    v  Text    i  Ask    I  Model    g  Review",
            ),
            l.t("/  查找    q  退出", "/  Search    q  Quit"),
            l.t("A  关于", "A  About"),
        ];
        match self.view.page {
            Page::Research => lines.insert(
                0,
                l.t(
                    "b  新尝试    f  原文    h  历史    g  研究操作",
                    "b  Attempt    f  Source    h  History    g  Actions",
                ),
            ),
            Page::Palace => lines.insert(
                0,
                l.t(
                    "w  提到这里    l  关联    d  建议    b  转为问题    ]  展开",
                    "w  Mentions    l  Link    d  Suggestions    b  Question    ]  Expand",
                ),
            ),
            Page::Timeline => lines.insert(
                0,
                l.t(
                    "[ ]  年月日    w  时间依据    y  年鉴    g  操作",
                    "[ ]  Zoom    w  Time    y  Yearbook    g  Actions",
                ),
            ),
            Page::Library => lines.insert(
                0,
                l.t(
                    "[ ]  分类    y  复制路径    Ctrl+P  原件操作",
                    "[ ]  Browse    y  Copy path    Ctrl+P  Actions",
                ),
            ),
            Page::Museum => lines.insert(
                0,
                l.t(
                    "b  代表作    d  收录    w  清单    y  摘要    z  撤销核实",
                    "b  Feature    d  Collect    w  Export    y  Copy    z  Undo",
                ),
            ),
            Page::Review => lines.insert(
                0,
                l.t(
                    "Space  勾选    g  操作    h  历史    z  撤销核实",
                    "Space  Select    g  Actions    h  History    z  Undo",
                ),
            ),
            _ => (),
        }
        if self.view.page == Page::Monitor {
            lines.insert(
                0,
                l.t(
                    "e  错误    w  警告    b  书签",
                    "e  Error    w  Warning    b  Bookmark",
                ),
            );
            lines.insert(1, l.t("[ ]  命中位置或书签", "[ ]  Matches or bookmarks"));
            lines.insert(
                0,
                l.t(
                    "Space  跟随    /  日志查找    y  复制选中行",
                    "Space  Follow    /  Find in log    y  Copy line",
                ),
            );
            lines.insert(
                1,
                l.t(
                    "z  重排进程    Ctrl+P  任务操作",
                    "z  Rank processes    Ctrl+P  Task actions",
                ),
            );
        }
        if self.view.page == Page::Search && self.view.stat.is_none() {
            lines.insert(0, l.t("Tab  档案与文件", "Tab  Records / files"));
        }
        if matches!(self.view.page, Page::Projects | Page::Home) {
            lines.insert(0, l.t("b  置顶    .  记录停点", "b  Pin    .  Next step"));
        }
        if self.view.page == Page::Search || self.view.page == Page::Projects {
            lines.insert(
                0,
                l.t("d  完整路径    o  定位", "d  Full paths    o  Locate"),
            );
        }
        if self.view.page == Page::Projects {
            lines.insert(
                0,
                l.t("← →  切换操作    ↓  文件", "← →  Actions    ↓  Files"),
            );
            lines.insert(
                1,
                l.t(
                    "w  常用文件    [ ]  调整顺序",
                    "w  Pin file    [ ]  Reorder",
                ),
            );
            lines.insert(2, l.t("/  查找项目文件", "/  Find project files"));
        }
        if matches!(self.view.page, Page::Home | Page::Projects) || self.view.reading.is_some() {
            lines.insert(0, l.t("h  上一个项目", "h  Last project"));
        }
        self.old.sheet(
            l.t("操作帮助", "Help"),
            lines
                .into_iter()
                .map(|line| super::super::shortcuts().label(line))
                .collect(),
            None,
            None,
        );
    }

    pub(super) fn project_menu(&mut self) {
        let l = self.old.look;
        let mut entries = vec![
            (l.t("速记", "Quick note").into(), Action::Note),
            (
                l.t("记录停点", "Next step").into(),
                Action::Prompt(Prompt::Next),
            ),
            (
                l.t("编辑目标", "Set goal").into(),
                Action::Prompt(Prompt::Goal),
            ),
            (
                if self.current()["pinned"] == 1 {
                    l.t("取消置顶", "Unpin")
                } else {
                    l.t("置顶", "Pin")
                }
                .into(),
                Action::Pin,
            ),
            (l.t("设为下次入口", "Start here").into(), Action::Startup),
            (l.t("查看文件", "Files").into(), Action::Files),
            (l.t("打开目录", "Open folder").into(), Action::Folder),
            (
                if self.current()["git_enabled"] == 1 {
                    l.t("停止读取 Git", "Disable Git")
                } else {
                    l.t("允许只读 Git 状态", "Allow read-only Git")
                }
                .into(),
                Action::Git,
            ),
        ];
        if self
            .old
            .featured
            .as_ref()
            .is_some_and(|(v, _, _)| v == self.id())
        {
            entries.insert(
                0,
                (
                    self.old.section_name(Section::Highlights).into(),
                    Action::Featured,
                ),
            );
        }
        entries.extend(self.task_menu(true));
        self.menu(l.t("项目", "Project"), entries);
    }

    pub(super) fn palette(&mut self) {
        let l = self.old.look;
        let mut items = vec![
            (
                super::super::shortcuts()
                    .label(l.t("Ctrl+K   全库查找", "Ctrl+K   Search workspace")),
                Action::Prompt(Prompt::Query),
            ),
            (
                super::super::shortcuts().label(l.t("Ctrl+N   速记", "Ctrl+N   Quick note")),
                Action::Note,
            ),
            (l.t("返回总览", "Home").into(), Action::Home),
            (l.t("恢复上次工作", "Resume work").into(), Action::Resume),
            (
                l.t("返回上一个对象", "Back to previous object").into(),
                Action::Back,
            ),
            (
                l.t("r   登记项目", "r   Register project").into(),
                Action::Register,
            ),
            (
                l.t("g   MCP 交接", "g   MCP handoff").into(),
                Action::Access,
            ),
            (
                l.t("查看最近速记", "View last note").into(),
                Action::LastNote,
            ),
            (
                l.t("Ctrl+Z   撤销速记", "Ctrl+Z   Undo note").into(),
                Action::UndoNote,
            ),
            (
                l.t("同义词", "Synonym").into(),
                Action::Prompt(Prompt::Keyword),
            ),
            (l.t("设为下次入口", "Start here").into(), Action::Startup),
            (
                l.t("取消指定入口", "Use last activity").into(),
                Action::Reset,
            ),
            (
                l.t("暂停或恢复历史", "Toggle history").into(),
                Action::History,
            ),
            (
                l.t("清除工作历史", "Clear history").into(),
                Action::ClearHistory,
            ),
            (l.t("切换工作区", "Switch workspace").into(), Action::Choose),
            (l.t("设置", "Settings").into(), Action::Settings),
            (l.t("关于", "About").into(), Action::About),
            (l.t("快捷键", "Shortcuts").into(), Action::Help),
            (l.t("档案命令", "Archive commands").into(), Action::Legacy),
        ];
        if let Some(d) = &self.old.desk {
            use super::super::desk::Page as Tool;
            items.truncate(2);
            items.extend([
                (
                    l.t("搜索当前工具", "Search this tool").into(),
                    Action::Tool(Key::Char('/')),
                ),
                (l.t("详情", "Details").into(), Action::Tool(Key::Enter)),
                (l.t("刷新", "Refresh").into(), Action::Tool(Key::Char('r'))),
                (l.t("返回", "Back").into(), Action::Tool(Key::Esc)),
            ]);
            if d.page == Tool::Files && !self.old.demo() {
                for (name, key) in [
                    (l.t("定位", "Locate"), 'o'),
                    (l.t("切换范围", "Scope"), 'a'),
                    (l.t("标记", "Mark"), 'm'),
                    (l.t("交接", "Handoff"), 'g'),
                ] {
                    items.push((name.into(), Action::Tool(Key::Char(key))))
                }
            }
            items.push((l.t("快捷键", "Shortcuts").into(), Action::Help));
            self.menu(l.t("工具", "Tools"), items);
            return;
        }
        if self.current()["kind"] == "project" {
            items.insert(
                2,
                (
                    l.t("记录停点", "Next step").into(),
                    Action::Prompt(Prompt::Next),
                ),
            );
            items.insert(
                3,
                (
                    l.t("编辑目标", "Set goal").into(),
                    Action::Prompt(Prompt::Goal),
                ),
            );
            items.insert(4, (l.t("置顶或取消置顶", "Toggle pin").into(), Action::Pin));
            if !self.old.demo() {
                if self.current()["git_enabled"] == 1 {
                    items.push((
                        l.t("刷新 Git 状态", "Refresh Git status").into(),
                        Action::RefreshGit,
                    ));
                    items.push((l.t("停止读取 Git", "Disable Git").into(), Action::Git));
                } else {
                    items.push((
                        l.t("允许只读 Git 状态", "Allow read-only Git").into(),
                        Action::Git,
                    ));
                }
            }
        }
        if self.view.page == Page::Projects && !self.id().is_empty() {
            items.push((
                Prompt::Document.title(l).into(),
                Action::Prompt(Prompt::Document),
            ));
        }
        if !self.old.demo() {
            items.push((
                l.t("上一个项目", "Previous project").into(),
                Action::PreviousProject,
            ));
            if let Some(doc) = self.doc() {
                let pinned = doc["favorite"].is_number();
                let name = if pinned {
                    l.t("移出工作集", "Unpin file")
                } else {
                    l.t("加入工作集", "Pin file")
                };
                items.insert(0, (name.into(), Action::Favorite(0)));
                if pinned {
                    items.push((
                        l.t("常用文件上移", "Move favorite up").into(),
                        Action::Favorite(-1),
                    ));
                    items.push((
                        l.t("常用文件下移", "Move favorite down").into(),
                        Action::Favorite(1),
                    ));
                }
            }
        }
        if self.current()["note_source"]["id"].is_string() {
            items.push((
                l.t("回到速记来源", "Return to note source").into(),
                Action::NoteSource,
            ));
        }
        if self.old.featured.is_some() {
            items.push((
                self.old.section_name(Section::Highlights).into(),
                Action::Featured,
            ));
        }
        if !self.old.demo() {
            items.push((
                l.t("F6   自上次以来", "F6   Since last visit").into(),
                Action::Changes,
            ));
            items.push((
                l.t("移除目录索引", "Remove directory index").into(),
                Action::RemoveIndex,
            ));
        }
        for page in PAGES {
            items.push((page.name(l).into(), Action::Page(page)));
        }
        for (i, n) in self.stats.iter().enumerate().filter(|(_, n)| **n > 0) {
            items.push((
                format!(
                    "{}    {} {n}",
                    l.t("工作区", "Workspace"),
                    layout::stat_name(l, i)
                ),
                Action::Stat(i),
            ));
        }
        if self.view.page == Page::Search && self.view.stat.is_none() {
            for (i, token) in self
                .view
                .query
                .split_whitespace()
                .enumerate()
                .filter(|(_, s)| ws::condition(s))
            {
                items.push((
                    format!("{}   {token}", l.t("移除条件", "Remove filter")),
                    Action::DropFilter(Some(i)),
                ));
            }
            items.push((
                l.t("切换档案或文件", "Records or files").into(),
                Action::FilterFiles,
            ));
        }
        items.splice(0..0, self.archive_menu());
        items.splice(0..0, self.recall_menu());
        items.extend(self.task_menu(true));
        if self.view.page == Page::Projects {
            for (k, &count) in self.view.groups.counts.iter().enumerate() {
                if count == 0 {
                    continue;
                }
                let verb = if self.view.groups.closed[k] {
                    l.t("展开", "Expand")
                } else {
                    l.t("折叠", "Collapse")
                };
                items.push((format!("{verb}  {}", project::name(l, k)), Action::Fold(k)));
            }
        }
        self.menu(l.t("命令", "Commands"), items);
    }

    pub(super) fn anchor(&self) -> String {
        if let Some(d) = &self.old.desk {
            return d
                .current()
                .map(|r| field(r, "path").to_owned())
                .unwrap_or_default();
        }
        let row = self.doc().unwrap_or_else(|| self.current());
        let file = field(row, "path");
        if field(row, "kind") == "project" || file.is_empty() {
            field(row, "anchor").into()
        } else {
            file.into()
        }
    }

    fn submit(&mut self, prompt: Prompt, val: &str, source: bool) -> Result<()> {
        let db = self.old.db;
        let l = self.old.look;
        let id = self.id().to_owned();
        let text = val.trim();
        match prompt {
            Prompt::Note => {
                let project = field(self.current(), "project");
                let tool = self
                    .old
                    .desk
                    .as_ref()
                    .map(|d| d.record_id().unwrap_or_default());
                let origin = if !source {
                    ""
                } else if let Some(ref key) = tool {
                    key
                } else if self.legacy {
                    self.old.id()
                } else if project.is_empty() {
                    &id
                } else {
                    project
                };
                let anchor = if source { self.anchor() } else { String::new() };
                self.last_note = ws::capture(db, text, origin, &anchor)?;
                self.draft.clear();
                self.old.message = l.t("速记已保存", "Note saved").into();
                self.refresh()?;
            }
            Prompt::Query => self.find(text.into(), false)?,
            Prompt::Document => {
                ensure!(!text.is_empty(), "请填写文件名或路径");
                let files = ws::find_docs(db, &id, "", text)?;
                ensure!(!files.is_empty(), "没有匹配文件");
                let options = files
                    .iter()
                    .enumerate()
                    .map(|(i, row)| {
                        let label = row["short_path"]
                            .as_str()
                            .unwrap_or_else(|| field(row, "title"));
                        (label.to_string(), Action::SelectDoc(i))
                    })
                    .collect();
                self.pending = json!(files);
                self.menu(Prompt::Document.title(l), options);
            }
            Prompt::Filter if self.view.page == Page::Library && self.view.shelf.mode == 0 => {
                self.filter_branch(text)?
            }
            Prompt::Filter => {
                self.view.query = text.into();
                self.refresh()?;
            }
            Prompt::Next | Prompt::Goal => {
                let key = if prompt == Prompt::Next {
                    "next_step"
                } else {
                    "goal"
                };
                ws::project_setting(db, &id, key, text, Some(&self.anchor()))?;
                self.refresh()?;
                self.old.message = l.t("已保存", "Saved").into();
            }
            Prompt::Recall(input) => self.recall_input(input, text)?,
            Prompt::Manage(input) => self.task_input(input, text)?,
            Prompt::Associate => self.lookup_target(text)?,
            Prompt::Destination => self.export_destination(text)?,
            Prompt::LocatePath => {
                let v = files::inspect_location(
                    db,
                    field(&self.view.detail, "file_id"),
                    std::path::Path::new(text),
                )?;
                let mut lines = vec![
                    text.into(),
                    format!("原件   {}", field(&v, "expected")),
                    format!("此处   {}", field(&v, "actual")),
                ];
                if v["actual"] != v["expected"] {
                    self.old.sheet("版本不同", lines, None, None);
                } else {
                    self.pending = v;
                    lines.push("补记位置 1    原件改动 0".into());
                    self.confirm("补记位置", lines, Action::Archive(archive::Op::AcceptPath));
                }
            }
            Prompt::Keyword => {
                let (a, b) = text.split_once('=').context("词语 = 别名")?;
                ensure!(
                    !a.trim().is_empty() && !b.trim().is_empty() && !self.old.demo(),
                    "同义词无效"
                );
                db.execute(
                    "INSERT OR REPLACE INTO keywords(word,synonym) VALUES(?,?)",
                    [&a.trim().to_ascii_lowercase(), b.trim()],
                )?;
                self.synonyms
                    .insert(a.trim().to_ascii_lowercase(), b.trim().to_lowercase());
            }
        }
        Ok(())
    }

    pub(super) fn modal_event(&mut self, mut event: Event) -> Result<()> {
        if let Event::Mouse(e) = event {
            use crossterm::event::{KeyEvent, KeyModifiers, MouseButton, MouseEventKind as Kind};
            let code = match e.kind {
                Kind::ScrollUp => Key::Up,
                Kind::ScrollDown => Key::Down,
                Kind::Down(MouseButton::Left) => {
                    if let Some(which) = self
                        .form_keys
                        .iter()
                        .position(|r| r.contains((e.column, e.row).into()))
                    {
                        return self.modal_event(Event::Key(KeyEvent::from(
                            [Key::Enter, Key::Esc][which],
                        )));
                    }
                    let Some((_, index)) = self
                        .choices
                        .iter()
                        .find(|(r, _)| r.contains((e.column, e.row).into()))
                    else {
                        return Ok(());
                    };
                    match self.modal.as_mut() {
                        Some(Modal::Menu { pos, .. } | Modal::NoteExit { pos, .. }) => {
                            *pos = *index;
                            Key::Enter
                        }
                        Some(Modal::Confirm { yes, .. }) => {
                            *yes = *index == 1;
                            Key::Enter
                        }
                        Some(Modal::Form { .. }) => Key::Tab,
                        _ => Key::Esc,
                    }
                }
                _ => return Ok(()),
            };
            event = Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
        }
        let Some(mut m) = self.modal.take() else {
            return Ok(());
        };
        let k = key(&event);
        match &mut m {
            Modal::Form {
                prompt,
                editor,
                source,
            } => match k {
                Some(Key::Esc) => {
                    if let Prompt::Manage(i) = *prompt {
                        if i != control::Input::LogSearch {
                            return self.manage(control::Op::Edit);
                        }
                    }
                    if matches!(
                        *prompt,
                        Prompt::Note | Prompt::Recall(recall::Input::Attempt)
                    ) && !editor.value.trim().is_empty()
                    {
                        self.modal = Some(Modal::NoteExit {
                            prompt: *prompt,
                            draft: editor.value.clone(),
                            source: *source,
                            pos: 0,
                        });
                    }
                    return Ok(());
                }
                Some(Key::Tab | Key::BackTab) if *prompt == Prompt::Note => *source = !*source,
                Some(Key::Tab | Key::BackTab)
                    if matches!(prompt, Prompt::Filter | Prompt::Query)
                        && self.view.page != Page::Home =>
                {
                    *prompt = if *prompt == Prompt::Filter {
                        Prompt::Query
                    } else {
                        Prompt::Filter
                    }
                }
                Some(Key::Enter) => {
                    let result = self.submit(*prompt, &editor.value, *source);
                    if let Err(err) = result {
                        self.old.message = err.to_string();
                        self.modal = Some(m);
                    }
                    return Ok(());
                }
                _ => editor.edit(event),
            },
            Modal::Menu {
                items, filter, pos, ..
            } => {
                let matches = filtered(items, &filter.value, &self.synonyms);
                let last = matches.len().saturating_sub(1);
                match k {
                    Some(Key::Esc) => {
                        self.task_esc(items);
                        return Ok(());
                    }
                    Some(Key::Up | Key::BackTab) => *pos = if *pos == 0 { last } else { *pos - 1 },
                    Some(Key::Down | Key::Tab) => *pos = if *pos >= last { 0 } else { *pos + 1 },
                    Some(Key::PageDown) => *pos = (*pos + 10).min(last),
                    Some(Key::PageUp) => *pos = pos.saturating_sub(10),
                    Some(Key::Enter) => {
                        if let Some(index) = matches.get(*pos) {
                            return self.direct(items[*index].1);
                        }
                    }
                    _ => {
                        filter.edit(event);
                        *pos = 0;
                    }
                }
            }
            Modal::Confirm { action, yes, .. } => match k {
                Some(Key::Esc) => return self.task_cancel(*action),
                Some(Key::Up) => self.confirm_scroll = self.confirm_scroll.saturating_sub(1),
                Some(Key::Down) => self.confirm_scroll = self.confirm_scroll.saturating_add(1),
                Some(Key::PageUp) => self.confirm_scroll = self.confirm_scroll.saturating_sub(10),
                Some(Key::PageDown) => self.confirm_scroll = self.confirm_scroll.saturating_add(10),
                Some(Key::Home) => self.confirm_scroll = 0,
                Some(Key::End) => self.confirm_scroll = usize::MAX,
                Some(Key::Enter) => {
                    if *yes {
                        return self.direct(*action);
                    }
                    return self.task_cancel(*action);
                }
                Some(Key::Right) => *yes = true,
                Some(Key::Left) => *yes = false,
                Some(Key::Tab | Key::BackTab) => *yes = !*yes,
                _ => {}
            },
            Modal::NoteExit {
                prompt,
                draft,
                source,
                pos,
            } => match k {
                Some(Key::Up | Key::BackTab) => *pos = (*pos + 2) % 3,
                Some(Key::Down | Key::Tab) => *pos = (*pos + 1) % 3,
                Some(Key::Esc | Key::Enter) => {
                    if *pos == 0 || k == Some(Key::Esc) {
                        self.modal = Some(Modal::Form {
                            prompt: *prompt,
                            editor: Editor::new(draft),
                            source: *source,
                        });
                    } else if matches!(*prompt, Prompt::Recall(recall::Input::Attempt)) {
                        let body = if *pos == 1 { draft.as_str() } else { "" };
                        crate::memory::draft(
                            self.old.db,
                            field(&self.pending, "question"),
                            body,
                            field(&self.pending, "clue"),
                        )?;
                        self.refresh()?;
                    } else if *pos == 1 {
                        self.draft = draft.clone()
                    } else {
                        self.draft.clear()
                    }
                    return Ok(());
                }
                _ => {}
            },
        }
        self.modal = Some(m);
        Ok(())
    }

    pub(super) fn dialog(&mut self, f: &mut Frame) {
        let l = self.old.look;
        let area = f.area();
        f.buffer_mut().set_style(area, l.shade());
        let source_hint = self.anchor();
        let name = if let Some(d) = &self.old.desk {
            d.current()
                .map(|r| field(r, "title").to_owned())
                .unwrap_or_default()
        } else if self.legacy {
            field(&self.old.record, "title").to_owned()
        } else {
            field(self.current(), "title").to_owned()
        };
        match self.modal.as_mut().unwrap() {
            Modal::Form {
                prompt,
                editor,
                source,
            } => {
                let r = l.popup(f, area, prompt.title(l), 82, 7);
                editor.draw(f, r, 0, l);
                let note = if !self.old.message.is_empty() {
                    self.old.message.clone()
                } else if *prompt == Prompt::Note {
                    if *source && !name.is_empty() {
                        format!("{name}  {source_hint}")
                    } else if !name.is_empty() {
                        l.t("不带来源", "No source").into()
                    } else {
                        String::new()
                    }
                } else if matches!(prompt, Prompt::Filter | Prompt::Query)
                    && self.view.page != Page::Home
                {
                    if *prompt == Prompt::Filter {
                        l.t("切到全库", "Search workspace")
                    } else {
                        l.t("切到当前页", "Filter page")
                    }
                    .into()
                } else {
                    String::new()
                };
                cell(f, r, 0, 2, r.width, &path(&note, r.width), l.soft());
                if !note.is_empty()
                    && self.old.message.is_empty()
                    && matches!(prompt, Prompt::Note | Prompt::Query | Prompt::Filter)
                {
                    self.choices.push((part(r, 0, 2, r.width, 1), 0));
                }
                let save = if matches!(prompt, Prompt::Query | Prompt::Filter | Prompt::Document) {
                    l.t("查找", "Find")
                } else {
                    l.t("保存", "Save")
                };
                self.form_keys = hints(
                    f,
                    part(r, 0, r.height.saturating_sub(1), r.width, 1),
                    l,
                    &[("Enter", save), ("Esc", l.t("取消", "Cancel"))],
                    "",
                );
            }
            Modal::Menu {
                title,
                items,
                filter,
                pos,
            } => {
                let indices = filtered(items, &filter.value, &self.synonyms);
                let r = l.popup(f, area, title, 76, 21.min(items.len() as u16 + 5));
                filter.draw(f, r, 0, l);
                let n = r.height.saturating_sub(2) as usize;
                let first = offset(*pos, indices.len(), n);
                for (i, index) in indices.iter().enumerate().skip(first).take(n) {
                    let y = (i - first + 1) as u16;
                    self.choices.push((part(r, 0, y, r.width, 1), i));
                    if i == *pos {
                        line(f, r, y, l.selected())
                    }
                    cell(
                        f,
                        r,
                        0,
                        y,
                        r.width,
                        &items[*index].0,
                        if i == *pos { l.selected() } else { l.panel() },
                    );
                }
                self.form_keys = hints(
                    f,
                    part(r, 0, r.height.saturating_sub(1), r.width, 1),
                    l,
                    &[
                        ("Enter", l.t("选择", "Choose")),
                        ("Esc", l.t("取消", "Cancel")),
                    ],
                    "",
                );
            }
            Modal::Confirm {
                title, lines, yes, ..
            } => {
                let r = l.popup(f, area, title, 86, 18);
                let content = lines
                    .iter()
                    .flat_map(|s| wrap(s, r.width))
                    .collect::<Vec<_>>();
                let n = r.height.saturating_sub(2) as usize;
                let total = content.len();
                self.confirm_scroll = self.confirm_scroll.min(total.saturating_sub(n));
                if total > n {
                    cell(
                        f,
                        r,
                        37,
                        r.height.saturating_sub(1),
                        r.width,
                        &format!("↑↓   {}/{}", self.confirm_scroll + n, total),
                        l.soft(),
                    );
                }
                for (i, txt) in content
                    .into_iter()
                    .skip(self.confirm_scroll)
                    .take(n)
                    .enumerate()
                {
                    cell(f, r, 0, i as u16, r.width, &txt, l.panel());
                }
                let y = r.height.saturating_sub(1);
                self.choices.push((part(r, 0, y, 10, 1), 0));
                self.choices.push((part(r, 12, y, 24, 1), 1));
                cell(
                    f,
                    r,
                    0,
                    y,
                    10,
                    l.t(" 取消 ", " Cancel "),
                    if !*yes { l.badge() } else { l.panel() },
                );
                cell(
                    f,
                    r,
                    12,
                    y,
                    r.width,
                    &format!(" {title} "),
                    if *yes { l.badge() } else { l.panel() },
                );
            }
            Modal::NoteExit { prompt, pos, .. } => {
                let r = l.popup(f, area, prompt.title(l), 40, 6);
                for (i, name) in [
                    l.t("继续编辑", "Continue editing"),
                    l.t("保留草稿", "Keep draft"),
                    l.t("放弃", "Discard"),
                ]
                .iter()
                .enumerate()
                {
                    self.choices.push((part(r, 0, i as u16, r.width, 1), i));
                    cell(
                        f,
                        r,
                        0,
                        i as u16,
                        r.width,
                        name,
                        if i == *pos { l.selected() } else { l.panel() },
                    );
                }
            }
        }
    }
}
