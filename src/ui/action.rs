use super::{
    editor::Editor,
    key,
    work::{array, field, App, Section, Task},
    Key,
};
use crate::files;
use anyhow::{ensure, Result};
use crossterm::event::Event;
use serde_json::Value;
use std::sync::atomic::Ordering;

pub(super) enum Command {
    Palette,
    Handoff,
    Share(&'static str, String),
    Ticket(Value),
    Proposal(String),
    ReviewDraft(bool),
    Revoke(String),
    Desk(super::desk::Page),
    Ocr,
    Text(bool),
    Read(String, bool),
    LanguageFor(String),
    Recognize(String, String),
    Model,
    Access,
    Snapshot,
    ForgetSnapshot,
    Doctor,
    Backup,
    Help,
    About,
    Names,
    Fun,
    Keys,
    Settings,
    AutoRefresh,
    Language,
    Color,
    Themes,
    SetTheme(super::Theme),
    Search,
    Ask,
    Paths,
    Open(bool),
    OpenAt(bool, Option<String>),
    Related,
    Jump(String),
    Section(Section),
    Register,
    Root,
    Remove,
    RemoveId(String, String),
    Scan,
    Cancel,
    Move,
    Undo,
    UndoId(String),
    New,
    Title,
    Summary,
    Alias,
    Tag,
    Status,
    Event,
    Evidence,
    Attach,
    Link,
    SetStatus(String),
    AttachId(String),
    Write(Input),
    EvidenceFile(String, String, Option<String>),
    Review(Value, bool),
}

pub(super) enum Input {
    DeskSearch,
    Snapshot,
    Provider,
    ModelQuestion,
    Query,
    Question,
    Register,
    Root,
    Target(String),
    New(String),
    Title,
    Summary,
    Alias,
    Tag,
    Event,
    Date(String),
    Relation(String),
    Field,
    Value(String),
    Locator(Value),
}

pub(super) enum Confirm {
    Share(Value),
    Proposal(Value),
    Draft(Value, bool),
    Revoke(String),
    Ocr(Box<crate::files::extract::Preview>),
    ClearText(Value),
    Access(String, bool),
    Model(Box<crate::model::Plan>),
    Snapshot(std::path::PathBuf),
    Register(String),
    Root(String),
    Scan(Vec<(String, String)>),
    Remove(String),
    Move(Value),
}

pub(super) struct Sheet {
    pub title: String,
    pub lines: Vec<String>,
    pub scroll: u16,
    pub confirm: Option<Confirm>,
    pub yes: bool,
    pub locate: bool,
    pub links: Vec<(String, Command)>,
    pub back: Option<Command>,
}

pub(super) struct Menu {
    pub title: String,
    pub items: Vec<(String, Command)>,
    pub pos: usize,
    pub filter: Option<Editor>,
    pub back: Option<Command>,
}

impl Menu {
    pub fn matches(&self) -> Vec<usize> {
        let q = self
            .filter
            .as_ref()
            .map(|ed| ed.value.trim().to_lowercase())
            .unwrap_or_default();
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| q.is_empty() || item.0.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect()
    }
}

pub(super) enum Overlay {
    None,
    Menu(Menu),
    Input {
        title: String,
        hint: String,
        editor: Editor,
        action: Input,
    },
    Sheet(Sheet),
    Fun(usize),
}

impl App<'_> {
    pub fn sheet(
        &mut self,
        title: &str,
        lines: Vec<String>,
        confirm: Option<Confirm>,
        back: Option<Command>,
    ) {
        self.overlay = Overlay::Sheet(Sheet {
            title: title.into(),
            lines,
            scroll: 0,
            confirm,
            yes: false,
            locate: false,
            links: vec![],
            back,
        });
    }

    pub fn menu(
        &mut self,
        title: &str,
        items: Vec<(String, Command)>,
        filter: bool,
        back: Option<Command>,
    ) {
        if items.is_empty() {
            self.message = self.look.t("没有可选项。", "No matching items.").into();
            return;
        }
        self.overlay = Overlay::Menu(Menu {
            title: title.into(),
            items,
            pos: 0,
            filter: filter.then(Editor::default),
            back,
        });
    }

    pub fn fail(&mut self, err: anyhow::Error) {
        let l = self.look;
        let msg = if self.demo() {
            l.t(
                "演示库只允许浏览合成数据，请检查查询或选择其他记录。",
                "Demo is limited to synthetic data. Check the query or choose another record.",
            )
            .to_owned()
        } else {
            err.to_string()
        };
        self.sheet(l.t("操作未完成", "Action failed"), vec![msg], None, None);
    }

    pub fn settings(&self) -> Vec<(String, Command)> {
        let l = self.look;
        let mut list = vec![
            (
                format!(
                    "{}    {}",
                    l.t("语言", "Language"),
                    l.t("简体中文", "English")
                ),
                Command::Language,
            ),
            (
                format!(
                    "{}    {}",
                    l.t("颜色", "Colors"),
                    if l.color {
                        l.t("开启", "On")
                    } else {
                        l.t("关闭", "Off")
                    }
                ),
                Command::Color,
            ),
        ];
        if l.color {
            list.push((
                format!("{}    {}", l.t("主题", "Theme"), l.theme_name()),
                Command::Themes,
            ));
        }
        if !self.demo() {
            list.extend([
                (
                    l.t("添加索引根目录", "Add index root").into(),
                    Command::Root,
                ),
                (l.t("移除索引", "Remove index").into(), Command::Remove),
                (
                    format!(
                        "{}    {}",
                        l.t("自动更新", "Auto-refresh"),
                        if files::inventory::watch::enabled(self.db).unwrap_or(false) {
                            l.t("开启", "On")
                        } else {
                            l.t("关闭", "Off")
                        }
                    ),
                    Command::AutoRefresh,
                ),
                (
                    l.t("Prometheus 快照", "Prometheus snapshot").into(),
                    Command::Snapshot,
                ),
                (l.t("MCP 交接", "MCP handoff").into(), Command::Handoff),
                (l.t("备份档案", "Back up workspace").into(), Command::Backup),
                (
                    l.t("预览扫描范围", "Preview scan scope").into(),
                    Command::Scan,
                ),
            ]);
        }
        list.extend([
            (l.t("工作区检查", "Check workspace").into(), Command::Doctor),
            (
                l.t("快捷键与帮助", "Shortcuts & help").into(),
                Command::Help,
            ),
            (l.t("关于 Olympus", "About Olympus").into(), Command::About),
        ]);
        list
    }

    fn palette(&mut self) {
        let l = self.look;
        let mut items = vec![
            (l.t("/  搜索", "/  Search").into(), Command::Search),
            (
                l.t("i  引用式检索", "i  Offline answers with citations")
                    .into(),
                Command::Ask,
            ),
            (
                l.t("l  关联记录", "l  Related records").into(),
                Command::Related,
            ),
            (l.t("p  展开路径", "p  Expand paths").into(), Command::Paths),
            (
                l.t("o  定位文件", "o  Locate file").into(),
                Command::Open(false),
            ),
            (
                l.t("O  打开原件", "O  Open original").into(),
                Command::Open(true),
            ),
        ];
        items.push((
            l.t("v  阅读正文", "v  Indexed text").into(),
            Command::Text(false),
        ));
        for (i, page) in super::desk::PAGES.into_iter().enumerate() {
            items.push((
                format!("{}  F4  {}  {}", page.icon(), i + 1, page.title(l)),
                Command::Desk(page),
            ));
        }
        if !self.demo() {
            items.extend([
                (
                    l.t("g  MCP 交接", "g  MCP handoff").into(),
                    Command::Handoff,
                ),
                (
                    format!("{}  c  {}", super::icons::OCR, l.t("文字识别", "OCR")),
                    Command::Ocr,
                ),
                (
                    l.t("   清除正文缓存", "   Clear text cache").into(),
                    Command::Text(true),
                ),
                (
                    format!(
                        "{}  I  {}",
                        super::icons::COMPASS,
                        l.t("本机问答", "Local model")
                    ),
                    Command::Model,
                ),
                (
                    if self.record["privacy"] == "request" {
                        l.t("   撤回模型权限", "   Revoke model access")
                    } else {
                        l.t("   模型权限", "   Model access")
                    }
                    .into(),
                    Command::Access,
                ),
                (
                    l.t("   Prometheus 快照", "   Prometheus snapshot").into(),
                    Command::Snapshot,
                ),
                (
                    l.t("r  登记项目目录", "r  Register project directory")
                        .into(),
                    Command::Register,
                ),
                (l.t("s  扫描索引", "s  Scan roots").into(), Command::Scan),
                (l.t("x  取消扫描", "x  Cancel scan").into(), Command::Cancel),
                (l.t("n  新建档案", "n  New record").into(), Command::New),
                (
                    l.t("e  修改档案标题", "e  Edit title").into(),
                    Command::Title,
                ),
                (
                    l.t("   编辑摘要", "   Edit summary").into(),
                    Command::Summary,
                ),
                (l.t("a  添加别名", "a  Add alias").into(), Command::Alias),
                (l.t("t  添加标签", "t  Add tag").into(), Command::Tag),
                (
                    l.t("   修改状态或归档", "   Change status or archive")
                        .into(),
                    Command::Status,
                ),
                (
                    l.t("   添加事件与日期", "   Add dated event").into(),
                    Command::Event,
                ),
                (
                    l.t("   添加字段证据", "   Add evidence").into(),
                    Command::Evidence,
                ),
                (
                    l.t("   关联已索引文件", "   Attach indexed file").into(),
                    Command::Attach,
                ),
                (
                    l.t("   建立记录关联", "   Link records").into(),
                    Command::Link,
                ),
                (
                    l.t("m  移动或重命名原件", "m  Move or rename original")
                        .into(),
                    Command::Move,
                ),
                (
                    l.t("u  撤销文件操作", "u  Undo file operation").into(),
                    Command::Undo,
                ),
                (
                    l.t("   添加索引根目录", "   Add index root").into(),
                    Command::Root,
                ),
                (
                    l.t("   移除索引", "   Remove index").into(),
                    Command::Remove,
                ),
            ]);
        }
        if l.color {
            items.push((l.t("   主题", "   Theme").into(), Command::Themes));
        }
        items.extend([
            (l.t("   设置", "   Settings").into(), Command::Settings),
            (
                l.t("   语言 / English", "   Language / 中文").into(),
                Command::Language,
            ),
            (
                l.t("   开关颜色", "   Toggle colors").into(),
                Command::Color,
            ),
            (l.t("?  帮助", "?  Help").into(), Command::Help),
            (l.t("   关于", "   About").into(), Command::About),
        ]);
        for section in self
            .sections
            .iter()
            .filter(|s| !matches!(s, Section::Settings | Section::Tools))
        {
            items.push((
                format!("{}  {}", l.t("前往", "Go to"), self.section_name(*section)),
                Command::Section(*section),
            ));
        }
        self.menu(l.t("命令面板", "Command palette"), items, true, None);
    }

    pub fn command(&mut self, cmd: Command) -> Result<()> {
        use Command::*;
        let l = self.look;
        match cmd {
            Palette => self.palette(),
            Handoff if !self.demo() && self.record["suggestion"] == 1 && self.desk.is_none() => {
                self.menu(
                    l.t("审核分组", "Review group"),
                    vec![
                        (l.t("采纳", "Accept").into(), ReviewDraft(true)),
                        (l.t("放弃", "Dismiss").into(), ReviewDraft(false)),
                    ],
                    false,
                    None,
                )
            }
            ReviewDraft(accept) if !self.demo() => {
                let plan = crate::catalog::drafts::review(self.db, self.id())?;
                let mut lines = vec![
                    format!(
                        "{}    {}",
                        super::view::label(l, field(&plan, "kind")),
                        field(&plan, "title")
                    ),
                    String::new(),
                ];
                for item in array(&plan, "items") {
                    lines.push(field(item, "title").to_owned());
                    lines.push(field(item, "path").to_owned());
                }
                self.sheet(
                    if accept {
                        l.t("采纳分组", "Accept group")
                    } else {
                        l.t("放弃分组", "Dismiss group")
                    },
                    lines,
                    Some(Confirm::Draft(plan, accept)),
                    Some(Handoff),
                );
            }
            Handoff if !self.demo() => self.handoff_menu()?,
            Share(kind, id) if !self.demo() => self.share_preview(kind, &id)?,
            Ticket(item) if !self.demo() => self.ticket_menu(item),
            Proposal(token) if !self.demo() => self.proposal(&token)?,
            Revoke(token) if !self.demo() => self.sheet(
                l.t("移出交接队列", "Remove from queue"),
                vec![l
                    .t(
                        "已领取的材料无法收回。",
                        "Delivered materials cannot be recalled.",
                    )
                    .into()],
                Some(Confirm::Revoke(token)),
                Some(Handoff),
            ),
            Desk(page) => self.open_desk(page)?,
            Doctor => {
                let d = crate::db::doctor(self.db)?;
                self.sheet(
                    l.t("工作区检查", "Workspace health"),
                    vec![
                        format!("Olympus  {}", field(&d, "version")),
                        format!("SQLite   v{}", d["schema"]),
                        format!("{}  {}", l.t("完整性", "Integrity"), field(&d, "integrity")),
                        format!(
                            "{}  {}",
                            l.t("外键", "Foreign keys"),
                            field(&d, "foreign_keys")
                        ),
                    ],
                    None,
                    None,
                );
            }
            Settings => self.navigate(super::work::Section::Settings)?,
            AutoRefresh if !self.demo() => {
                let on = !files::inventory::watch::enabled(self.db)?;
                files::inventory::watch::configure(self.db, on)?;
                self.watch = None;
                if on {
                    self.sync_files()?;
                }
            }
            Section(s) => self.navigate(s)?,
            Color => self.look.color = !l.color,
            Themes => {
                use clap::ValueEnum;
                let items = super::Theme::value_variants()
                    .iter()
                    .map(|&theme| {
                        let name = super::Look { theme, ..l }.theme_name();
                        (name.into(), SetTheme(theme))
                    })
                    .collect();
                self.menu(l.t("主题", "Theme"), items, false, None);
                if let Overlay::Menu(menu) = &mut self.overlay {
                    menu.pos = l.theme as usize;
                }
            }
            SetTheme(theme) => self.look.theme = theme,
            Language => self.look.en = !l.en,
            Help => self.menu(
                l.t("帮助", "Help"),
                vec![
                    (l.t("快捷键与导航", "Keyboard & navigation").into(), Keys),
                    (l.t("关于", "About").into(), About),
                ],
                false,
                None,
            ),
            About => self.menu(
                l.t("关于", "About"),
                vec![
                    (l.t("名称与理念", "Name & philosophy").into(), Names),
                    (l.t("另一种解释", "Another explanation").into(), Fun),
                ],
                false,
                Some(Help),
            ),
            Names => self.sheet(
                l.t("名称与理念", "Name & philosophy"),
                vec![
                    format!("Project 00 — Olympus   v{}", env!("CARGO_PKG_VERSION")),
                    String::new(),
                    crate::brand::NAME.into(),
                    "个人档案与工具网络，服务于人的探索、整理与知识导航。".into(),
                    String::new(),
                    crate::brand::PHILOSOPHY.into(),
                    "保存、关联、探寻、思考、假设、实验、观察、发现。".into(),
                    String::new(),
                    "Built for one. Open to everyone.".into(),
                ],
                None,
                Some(About),
            ),
            Fun => self.overlay = Overlay::Fun(0),
            Keys => {
                let mut lines = vec![
                    l.t(
                        "/  搜索    type:award year:2025 tag:竞赛 status:active",
                        "/  Search    type:award year:2025 tag:prize status:active",
                    )
                    .into(),
                    l.t(
                        "Ctrl+P  命令面板，输入文字筛选命令",
                        "Ctrl+P  Command palette. Type to filter.",
                    )
                    .into(),
                    l.t(
                        "1 导航    2 列表    3 档案",
                        "1 Navigation    2 List    3 Record",
                    )
                    .into(),
                    l.t(
                        "Tab / Shift+Tab  切区   ↑ ↓ / j k  选择或滚动",
                        "Tab / Shift+Tab  Focus   ↑ ↓ / j k  Select or scroll",
                    )
                    .into(),
                    l.t(
                        "Enter  详情或展开关系   →  详情   ←  导航",
                        "Enter  Details or expand relation   →  Details   ←  Navigation",
                    )
                    .into(),
                    l.t(
                        "F2  文件树、展厅、时间线、关系图",
                        "F2  Files, gallery, timeline, graph",
                    )
                    .into(),
                    l.t("F3  切换主题", "F3  Cycle themes").into(),
                    l.t(
                        "F5  文件    F6  最近更新    o  定位",
                        "F5  Files    F6  Recent    o  Locate",
                    )
                    .into(),
                    l.t(
                        "F4  工具    ← →  切换    [ ]  年份    o  档案",
                        "F4  Tools    ← →  Switch    [ ]  Year    o  Record",
                    )
                    .into(),
                    l.t(
                        "l  关联   p  完整路径   o  定位   O  打开原件",
                        "l  Related   p  Full paths   o  Locate   O  Open original",
                    )
                    .into(),
                    l.t(
                        "i  离线引用检索，例如「我有哪些国奖」",
                        "i  Offline answers, e.g. 我有哪些国奖",
                    )
                    .into(),
                    l.t(
                        "Esc  返回或清除检索   Ctrl+U  清空输入",
                        "Esc  Back or clear search   Ctrl+U  Clear input",
                    )
                    .into(),
                    l.t("q / Ctrl+C  退出", "q / Ctrl+C  Quit").into(),
                ];
                if !self.demo() {
                    lines.extend([
                        String::new(),
                        l.t("f  原件    g  MCP 交接", "f  Originals    g  MCP handoff")
                            .into(),
                        l.t(
                            "文件页    a  精选或全部    m  标记",
                            "Files    a  Selected or all    m  Mark",
                        )
                        .into(),
                        l.t("进程页    r  重排", "Processes    r  Rank").into(),
                        l.t(
                            "r  登记目录   s  预览后扫描   x  取消",
                            "r  Register   s  Preview scan   x  Cancel",
                        )
                        .into(),
                        l.t(
                            "n  新建   e  修改标题   a  别名   t  标签",
                            "n  New   e  Title   a  Alias   t  Tag",
                        )
                        .into(),
                        l.t(
                            "档案页    m  移动预览    u  撤销",
                            "Records    m  Preview move    u  Undo",
                        )
                        .into(),
                        l.t("c  文字识别    I  本机问答", "c  OCR    I  Local model")
                            .into(),
                    ]);
                }
                self.sheet(
                    l.t("快捷键与导航", "Keyboard & navigation"),
                    lines,
                    None,
                    Some(Help),
                );
            }
            Search => self.prompt(Input::Query),
            Ask => self.prompt(Input::Question),
            Related => {
                let items = array(&self.record, "neighbors")
                    .iter()
                    .map(|r| {
                        (
                            format!(
                                "{}  {}  {}",
                                field(r, "direction"),
                                field(r, "relation"),
                                self.title(r)
                            ),
                            Jump(field(r, "id").into()),
                        )
                    })
                    .collect();
                self.menu(l.t("关联记录", "Related records"), items, false, None);
            }
            Jump(id) => self.go(&id)?,
            Paths => {
                let mut lines = Vec::new();
                for v in array(&self.record, "files")
                    .iter()
                    .chain(array(&self.record, "paths"))
                {
                    let state = field(v, "state");
                    lines.push(if state.is_empty() {
                        field(v, "path").into()
                    } else {
                        format!("[{state}]  {}", field(v, "path"))
                    });
                }
                for (_, p) in self
                    .roots
                    .iter()
                    .filter(|_| self.section == super::work::Section::Settings)
                {
                    lines.push(p.clone());
                }
                if lines.is_empty() {
                    lines.push(l.t("未关联文件。", "No files linked.").into());
                }
                self.sheet(l.t("完整路径", "Full paths"), lines, None, None);
            }
            Open(false)
                if self.record["originals"].as_u64().unwrap_or(0) > 0
                    && (self.record["kind"] != "project"
                        || array(&self.record, "paths").is_empty()) =>
            {
                self.reveal_original()?
            }
            Open(original) => {
                ensure!(
                    !self.id().is_empty(),
                    "{}",
                    l.t("请选择档案。", "Select a record.")
                );
                let items: Vec<_> = array(&self.record, "files")
                    .iter()
                    .filter(|v| v["state"] == "available")
                    .chain(
                        array(&self.record, "roots")
                            .iter()
                            .filter(|v| v["state"] != "offline"),
                    )
                    .chain(array(&self.record, "paths").iter().filter(|p| {
                        !original
                            && !array(&self.record, "roots")
                                .iter()
                                .any(|r| r["path"] == p["path"])
                    }))
                    .map(|v| {
                        let path = field(v, "path").to_owned();
                        (path.clone(), OpenAt(original, Some(path)))
                    })
                    .collect();
                if items.len() > 1 {
                    self.menu(
                        l.t("选择原件或目录", "Select file or directory"),
                        items,
                        true,
                        None,
                    );
                } else {
                    self.command(OpenAt(original, None))?;
                }
            }
            OpenAt(original, path) => {
                let file = files::open_at(self.db, self.id(), original, path.as_deref())?;
                self.message = if file["original"].as_bool() == Some(true) {
                    l.t("已请求打开原件。", "Original requested.")
                } else {
                    l.t("已定位到所在目录。", "Located containing folder.")
                }
                .into();
            }
            Cancel => {
                if let Some(job) = &self.job {
                    job.stop.store(true, Ordering::Relaxed);
                } else if let Some(worker) = &self.worker {
                    worker.cancel();
                } else if self
                    .watch
                    .as_ref()
                    .is_some_and(|w| w.scanning.load(Ordering::Acquire))
                {
                    self.watch = None;
                    self.message = l.t("已暂停更新", "Updates paused").into();
                } else {
                    self.message = l.t("没有正在执行的任务。", "No active job.").into();
                }
            }
            Text(false) | Read(_, false) => self.assist_command(cmd)?,
            Scan if !self.demo() => {
                self.stats()?;
                self.start(Task::Scope)?;
            }
            _ if self.demo() => {
                self.message = l
                    .t(
                        "演示库只读。退出后可新建空库。",
                        "Demo is read-only. Quit to create an empty workspace.",
                    )
                    .into()
            }
            _ if self.busy() => {
                self.message = l
                    .t(
                        "索引任务正在执行。按 x 取消。",
                        "Index busy. Press x to cancel.",
                    )
                    .into()
            }
            Backup => {
                let backup = crate::db::backup(self.db)?;
                self.sheet(
                    l.t("备份", "Backup"),
                    vec![backup.display().to_string()],
                    None,
                    None,
                );
            }
            Text(true)
            | Read(_, true)
            | Ocr
            | LanguageFor(_)
            | Recognize(..)
            | Model
            | Access
            | Snapshot
            | ForgetSnapshot => self.assist_command(cmd)?,
            _ => self.edit_command(cmd)?,
        }
        Ok(())
    }

    pub fn overlay_event(&mut self, event: Event) -> Result<()> {
        let code = if let Event::Mouse(mouse) = event {
            let Some(k) = self.popup.press(mouse, &mut self.overlay) else {
                return Ok(());
            };
            Some(k)
        } else {
            key(&event)
        };
        let mut overlay = std::mem::replace(&mut self.overlay, Overlay::None);
        match &mut overlay {
            Overlay::None => {}
            Overlay::Input { .. } if code == Some(Key::Esc) => return Ok(()),
            Overlay::Input { editor, .. } if code != Some(Key::Enter) => editor.edit(event),
            Overlay::Input { .. } => {
                if let Overlay::Input { editor, action, .. } = overlay {
                    self.submit(action, editor.value.trim().to_owned())?;
                }
                return Ok(());
            }
            Overlay::Fun(i) => match code {
                Some(Key::Left | Key::Right) => *i = 1 - *i,
                Some(Key::Esc | Key::Enter | Key::Char('q')) => {
                    return self.command(Command::About)
                }
                _ => {}
            },
            Overlay::Menu(menu) => {
                let matches = menu.matches();
                let last = matches.len().saturating_sub(1);
                let no_filter = menu.filter.is_none();
                match code {
                    Some(Key::Esc) => {
                        if let Some(back) = menu.back.take() {
                            self.command(back)?;
                        }
                        return Ok(());
                    }
                    Some(Key::Enter) if menu.pos < matches.len() => {
                        let (_, cmd) = menu.items.remove(matches[menu.pos]);
                        return self.command(cmd);
                    }
                    Some(Key::Up | Key::BackTab) => {
                        menu.pos = if menu.pos == 0 { last } else { menu.pos - 1 }
                    }
                    Some(Key::Down | Key::Tab) => {
                        menu.pos = if menu.pos >= last { 0 } else { menu.pos + 1 }
                    }
                    Some(Key::Char('j')) if no_filter => menu.pos = (menu.pos + 1).min(last),
                    Some(Key::Char('k')) if no_filter => menu.pos = menu.pos.saturating_sub(1),
                    Some(Key::PageDown) => menu.pos = (menu.pos + 10).min(last),
                    Some(Key::PageUp) => menu.pos = menu.pos.saturating_sub(10),
                    _ => {
                        if let Some(filter) = menu.filter.as_mut() {
                            filter.edit(event);
                            menu.pos = 0;
                        }
                    }
                }
            }
            Overlay::Sheet(s) => match code {
                Some(Key::Char('o')) if s.locate && self.desk.is_some() => {
                    self.desk_key(Key::Char('o'))?;
                    return Ok(());
                }
                Some(Key::Char('l')) if !s.links.is_empty() => {
                    self.menu(
                        self.look.t("选择引用档案", "Cited records"),
                        std::mem::take(&mut s.links),
                        false,
                        None,
                    );
                    return Ok(());
                }
                Some(Key::Esc) => {
                    if let Some(back) = s.back.take() {
                        self.command(back)?;
                    }
                    return Ok(());
                }
                Some(Key::Enter) => {
                    if let Some(action) = s.confirm.take() {
                        if s.yes {
                            self.confirm(action)?;
                        } else {
                            self.message = self.look.t("已取消。", "Cancelled.").into();
                        }
                    } else if let Some(back) = s.back.take() {
                        self.command(back)?;
                    }
                    return Ok(());
                }
                Some(Key::Left | Key::Char('n')) => s.yes = false,
                Some(Key::Right | Key::Char('y')) => s.yes = true,
                Some(Key::Tab | Key::BackTab) => s.yes = !s.yes,
                Some(Key::Down | Key::Char('j')) => s.scroll = s.scroll.saturating_add(1),
                Some(Key::Up | Key::Char('k')) => s.scroll = s.scroll.saturating_sub(1),
                Some(Key::PageDown) => s.scroll = s.scroll.saturating_add(10),
                Some(Key::PageUp) => s.scroll = s.scroll.saturating_sub(10),
                Some(Key::Home) => s.scroll = 0,
                _ => {}
            },
        }
        self.overlay = overlay;
        Ok(())
    }
}
