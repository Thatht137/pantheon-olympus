use super::*;

impl Input {
    pub(in crate::ui::acropolis) fn title(self, l: Look) -> &'static str {
        match self {
            Self::Name => l.t("任务名", "Task name"),
            Self::Program => l.t("程序绝对路径", "Absolute executable path"),
            Self::Args => l.t("参数数组    [\"-V\"]", "Arguments    [\"-V\"]"),
            Self::Env => l.t(
                "变量名数组    [\"DATA_DIR\"]",
                "Environment names    [\"DATA_DIR\"]",
            ),
            Self::Work => l.t(
                "工作目录    留空用项目根目录",
                "Folder    Blank for project root",
            ),
            Self::LogSearch => l.t("查找日志", "Find in log"),
        }
    }
}

fn array_text(list: &[String]) -> String {
    if list.is_empty() {
        String::new()
    } else {
        json!(list).to_string()
    }
}

fn parse(s: &str) -> Result<Vec<String>> {
    if s.is_empty() {
        Ok(vec![])
    } else {
        serde_json::from_str(s).context("请使用带双引号的字符串数组")
    }
}

fn settings(l: Look) -> Vec<(String, Action)> {
    vec![
        item(l.t("本机任务", "Local tasks"), Op::Jobs),
        item(l.t("在编辑器打开", "Open editor"), Op::Tool("editor")),
        item(l.t("打开终端", "Open terminal"), Op::Tool("terminal")),
        item(l.t("本机目录", "Device folder"), Op::SelectPath),
        item(l.t("工具与授权", "Tools and permissions"), Op::Settings),
    ]
}
impl Deck<'_> {
    pub(in crate::ui::acropolis) fn task_menu(&self, all: bool) -> Vec<(String, Action)> {
        let l = self.old.look;
        if self.view.page == Page::Monitor {
            return self.monitor_menu();
        }
        if self.current()["kind"] != "project" || self.old.demo() {
            return vec![];
        }
        let mut entries = settings(l);
        if all {
            for s in ["active", "paused", "completed", "archived"] {
                if self.current()["status"] != s {
                    entries.push(item(
                        &format!("{}{}", l.t("设为", "Set "), layout::status(l, s)),
                        Op::Status(s),
                    ));
                }
            }
        }
        entries
    }
    pub(in crate::ui::acropolis) fn task_field(&self, input: Input) -> String {
        if input == Input::LogSearch {
            return self.view.control.filter.clone();
        }
        let Some(s) = &self.control.edit else {
            return String::new();
        };
        match input {
            Input::Name => s.name.clone(),
            Input::Program => s.program.clone(),
            Input::Work => s.cwd.clone(),
            Input::Args => array_text(&s.args),
            Input::Env => array_text(&s.env),
            Input::LogSearch => unreachable!(),
        }
    }
    pub(in crate::ui::acropolis) fn task_input(&mut self, input: Input, text: &str) -> Result<()> {
        if input == Input::LogSearch {
            self.hold_log();
            self.view.control.filter = text.to_lowercase();
            self.view.control.context = false;
            self.view.scroll = 0;
            self.view.zone = Zone::Side;
            return Ok(());
        }
        let s = self.control.edit.as_mut().context("没有编辑目标")?;
        match input {
            Input::Name => s.name = text.into(),
            Input::Program => s.program = text.trim_matches('"').into(),
            Input::Work => s.cwd = text.trim_matches('"').into(),
            Input::Args => {
                let args = parse(text)?;
                tasks::check_args(&args)?;
                s.args = args;
            }
            Input::Env => {
                let env = parse(text)?;
                tasks::check_env(&env)?;
                s.env = env;
            }
            Input::LogSearch => unreachable!(),
        }
        self.task_editor(Some(input))
    }
    fn task_editor(&mut self, after: Option<Input>) -> Result<()> {
        use Input::*;
        let l = self.old.look;
        let s = self.control.edit.as_ref().context("没有编辑目标")?;
        let job = s.role == "job";
        let fields: &[Input] = if job {
            &[Name, Program, Args, Work, Env]
        } else {
            &[Program]
        };
        let mut options = vec![];
        for &field in fields {
            let label = match field {
                Args => "参数",
                Work => "工作目录",
                Env => "环境变量",
                _ => field.title(l),
            };
            let mut value = self.task_field(field);
            if field == Work && value.is_empty() {
                value = "项目根目录".into();
            }
            options.push(item(&format!("{label}    {value}"), Op::Field(field)));
        }
        if job {
            options.push(item(
                if s.log == "memory" {
                    "日志    仅内存"
                } else {
                    "日志    关闭"
                },
                Op::ToggleLog,
            ));
        }
        options.push(item(l.t("预览配置", "Preview configuration"), Op::Check));
        options.push(item(l.t("放弃修改", "Discard"), Op::Discard));
        let next = after
            .and_then(|v| fields.iter().position(|&f| f == v))
            .map_or(0, |i| i + 1);
        self.menu(l.t("本机设置", "Device settings"), options);
        if let Some(Modal::Menu { pos, .. }) = &mut self.modal {
            *pos = next;
        }
        Ok(())
    }
    pub(in crate::ui::acropolis) fn task_cancel(&mut self, action: Action) -> Result<()> {
        self.cancel_quit(action);
        if matches!(action, Action::Manage(Op::Save | Op::Discard)) {
            self.task_editor(None)?;
        }
        Ok(())
    }
    pub(in crate::ui::acropolis) fn task_esc(&mut self, items: &[(String, Action)]) {
        if items.iter().any(|x| x.1 == Action::Manage(Op::Check)) {
            self.menu(
                "本机设置",
                vec![
                    item("继续编辑", Op::Edit),
                    item("保留到本次会话", Op::RestartEdit),
                    item("放弃", Op::Discard),
                ],
            );
        }
    }
    fn preview_task(&mut self, save: bool, remember: bool) -> Result<()> {
        let db = self.old.db;
        let s = self.control.edit.as_ref().context("未选择配置")?;
        let plan = if save {
            tasks::review(db, s)?
        } else {
            tasks::preview(db, s)?
        };
        if !save && plan.trusted && !remember {
            return self.start_task(plan, false, false);
        }
        let mut lines = vec![
            format!(
                "项目    {}    {}",
                field(self.current(), "title"),
                plan.root.display()
            ),
            format!("本机    {}    {}", &plan.device[..8], s.name),
            format!("程序    {}", plan.program.display()),
            format!("参数    {}", json!(&plan.argv)),
            format!("目录    {}", plan.work.display()),
            format!("变量名  {}", json!(&s.env)),
            if s.log == "memory" {
                "日志    仅内存，保留末尾 512 行"
            } else {
                "日志    关闭"
            }
            .into(),
            "权限    当前用户".into(),
        ];
        let (title, action) = if save {
            lines.push("只保存配置。修改后需重新授权。".into());
            ("保存配置", Op::Save)
        } else if remember {
            lines.push("此设备按相同配置启动时不再询问。可从工具与授权中撤销。".into());
            ("启动并记住", Op::Launch(true))
        } else {
            ("启动", Op::Launch(false))
        };
        self.control.plan = Some(plan);
        self.confirm(title, lines, Action::Manage(action));
        Ok(())
    }
    fn start_task(&mut self, plan: Preview, confirmed: bool, remember: bool) -> Result<()> {
        ensure!(!self.control.quit, "正在退出");
        ensure!(self.id() == plan.spec.project, "项目已变化");
        let id = self
            .control
            .runner
            .launch(self.old.db, &plan, confirmed, remember)?;
        self.control.edit = None;
        self.control.plan = None;
        self.old.message.clear();
        self.reload_jobs()?;
        self.refresh()?;
        if !id.is_empty() {
            self.monitor_page(&id)?;
        }
        Ok(())
    }
    pub(super) fn task_settings(&mut self, op: Op) -> Result<()> {
        use Op::*;
        let db = self.old.db;
        let id = self.id().to_owned();
        let l = self.old.look;
        ensure!(
            !self.old.demo() && self.current()["kind"] == "project",
            "请在私人工作区选择项目"
        );
        match op {
            Settings | Jobs | Tool(_) => {
                self.control.specs = tasks::definitions(db, &id)?;
                if op == Jobs {
                    if let Some(task) = self.control.recent.iter().find(|t| {
                        t["project"] == id
                            && self
                                .control
                                .specs
                                .iter()
                                .any(|s| s.role == "job" && s.id == t["task"])
                    }) {
                        self.control.specs.sort_by_key(|s| s.id != task["task"]);
                    }
                }
                let mut options = vec![];
                let role = match op {
                    Tool(r) => r,
                    Jobs => "job",
                    _ => "",
                };
                for (index, s) in self.control.specs.iter().enumerate() {
                    if !role.is_empty() && s.role != role {
                        continue;
                    }
                    let mut title = s.name.clone();
                    if self.control.runner.starting().any(|v| v.id == s.id) {
                        title = format!("{}   {}", s.name, status(l, "starting"));
                    } else if let Some(r) = self.control.recent.iter().find(|r| r["task"] == s.id) {
                        title = format!("{}   {}", s.name, status(l, field(r, "state")));
                    }
                    options.push(item(&title, Choose(index)));
                }
                if let Some(s) = &self.control.edit {
                    if s.project == id
                        && self.control.plan.is_none()
                        && !self.control.specs.contains(s)
                    {
                        options.push(item("继续编辑", Edit));
                    }
                }
                if matches!(op, Tool(_))
                    && options.len() == 1
                    && matches!(options[0].1, Action::Manage(Choose(_)))
                {
                    return self.direct(options[0].1);
                }
                if role.is_empty() || role == "job" {
                    options.push(item("新建任务", New("job")));
                }
                for (r, title) in [("terminal", "选择终端程序"), ("editor", "选择编辑器程序")]
                {
                    if (role.is_empty() || role == r)
                        && !self.control.specs.iter().any(|s| s.role == r)
                    {
                        options.push(item(title, New(r)));
                    }
                }
                if matches!(op, Tool(_)) {
                    options.push((l.t("打开目录", "Open folder").into(), Action::Folder));
                }
                options.push(item("查看监控", Show));
                self.menu(
                    if op == Jobs {
                        "本机任务"
                    } else {
                        "工具与授权"
                    },
                    options,
                );
            }
            Choose(n) => {
                let s = self.control.specs.get(n).context("配置已变化")?.clone();
                ensure!(
                    !self.control.runner.starting().any(|v| v.id == s.id),
                    "正在启动"
                );
                self.control.plan = None;
                let live = self.control.recent.iter().any(|v| {
                    v["task"] == s.id
                        && matches!(field(v, "state"), "starting" | "running" | "stopping")
                });
                let mut options = if live {
                    vec![item("查看监控", Show)]
                } else {
                    vec![
                        item("启动", Request(false)),
                        item("启动并记住授权", Request(true)),
                        item("修改配置", Edit),
                    ]
                };
                options.push(item("撤销授权", Forget(false)));
                if !live {
                    options.push(item("移除配置", Forget(true)));
                }
                self.menu(&s.name, options);
                self.control.edit = Some(s);
            }
            New(role) => {
                self.control.plan = None;
                self.control.edit = Some(Spec::empty(&id, role));
                self.task_editor(None)?;
            }
            Edit => {
                self.control.plan = None;
                self.task_editor(None)?;
            }
            Field(field) => self.form(Prompt::Manage(field)),
            ToggleLog => {
                let s = self.control.edit.as_mut().context("没有编辑目标")?;
                s.log = if s.log == "memory" { "off" } else { "memory" }.into();
                self.task_editor(Some(Input::Env))?;
            }
            Check => self.preview_task(true, false)?,
            Save => {
                let p = self.control.plan.take().context("请重新预览")?;
                let spec = tasks::save(db, &p)?;
                self.control.edit = None;
                self.old.message = l.t("已保存配置", "Configuration saved").into();
                return self.task_settings(if spec.role == "job" { Jobs } else { Settings });
            }
            RestartEdit => self.control.plan = None,
            Discard => {
                self.control.edit = None;
                self.control.plan = None;
            }
            Forget(remove) => {
                let s = self.control.edit.as_ref().context("配置已变化")?;
                self.confirm(
                    if remove {
                        "移除配置"
                    } else {
                        "撤销授权"
                    },
                    vec![s.name.clone(), s.program.clone()],
                    Action::Manage(Revoke(remove)),
                );
            }
            Revoke(remove) => {
                tasks::revoke(
                    db,
                    self.control.edit.as_ref().context("配置已变化")?,
                    remove,
                )?;
                self.control.edit = None;
                self.control.plan = None;
                self.old.message = if remove {
                    "已移除配置"
                } else {
                    "已撤销授权"
                }
                .into();
            }
            Request(remember) => self.preview_task(false, remember)?,
            Launch(remember) => {
                let plan = self.control.plan.take().context("请重新预览")?;
                self.start_task(plan, true, remember)?;
            }
            SelectPath => {
                let list = tasks::choices(db, &id)?;
                ensure!(!list.is_empty(), "请先登记目录");
                self.menu(
                    "本机目录",
                    list.iter()
                        .enumerate()
                        .map(|(i, v)| item(field(v, "path"), ReviewPath(i)))
                        .collect(),
                );
                self.control.paths = list;
            }
            ReviewPath(n) => {
                self.control.target =
                    field(self.control.paths.get(n).context("目录已变化")?, "path").into();
                self.confirm(
                    "绑定本机目录",
                    vec![
                        field(self.current(), "title").into(),
                        self.control.target.clone(),
                        "清除本项目的执行和 Git 读取授权。".into(),
                    ],
                    Action::Manage(Bind),
                );
            }
            Bind => {
                ensure!(
                    !self.control.runner.starting().any(|v| v.project == id),
                    "正在启动"
                );
                tasks::bind(db, &id, &self.control.target)?;
                self.git = Value::Null;
                self.git_job = None;
                self.git_refresh()?;
                self.refresh()?;
            }
            _ => anyhow::bail!("项目动作不可用"),
        }
        Ok(())
    }
}
