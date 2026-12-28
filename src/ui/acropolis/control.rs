use super::*;
use crate::tasks::{self, Preview, Runner, Spec};
mod log;
use log::Jump;
mod screen;
pub(super) use screen::grid;
mod editor;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Input {
    Name,
    Program,
    Args,
    Work,
    Env,
    LogSearch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Op {
    Settings,
    Jobs,
    Tool(&'static str),
    Choose(usize),
    New(&'static str),
    Edit,
    Field(Input),
    ToggleLog,
    Check,
    Save,
    Forget(bool),
    Revoke(bool),
    Request(bool),
    Launch(bool),
    SelectPath,
    ReviewPath(usize),
    Bind,
    Status(&'static str),
    ApplyStatus(&'static str),
    Show,
    Group(usize),
    Follow,
    Find,
    Mark,
    Jump(Jump),
    Copy,
    Inspect,
    Stop,
    ApplyStop(bool),
    Exit,
    CancelExit,
    RestartEdit,
    Discard,
    Reorder,
}

#[derive(Default)]
pub(super) struct State {
    group: usize,
    paused: Option<Vec<(usize, String)>>,
    filter: String,
    context: bool,
    end: usize,
    sort: usize,
}

#[derive(Default)]
pub(super) struct Control {
    pub(super) runner: Runner,
    marks: std::collections::HashMap<String, std::collections::BTreeSet<usize>>,
    pub(super) recent: Vec<Value>,
    pub(super) quit: bool,
    specs: Vec<Spec>,
    edit: Option<Spec>,
    paths: Vec<Value>,
    plan: Option<Preview>,
    target: String,
    tick: Option<Instant>,
    last_busy: usize,
}

pub(super) fn status(l: Look, s: &str) -> &'static str {
    match s {
        "starting" => l.t("启动中", "Starting"),
        "running" => l.t("运行", "Running"),
        "stopping" => l.t("停止中", "Stopping"),
        "stopped" => l.t("已停止", "Stopped"),
        "failed" => l.t("异常结束", "Failed"),
        "finished" => l.t("已结束", "Finished"),
        "unknown" => l.t("无法确认", "Unknown"),
        _ => l.t("未启动", "Ready"),
    }
}

impl Control {
    pub(super) fn open(db: &rusqlite::Connection) -> Result<Self> {
        tasks::recover(db)?;
        Ok(Self {
            recent: tasks::history(db)?,
            ..Default::default()
        })
    }
    pub(super) fn state(&self, project: &str, l: Look) -> String {
        if let Some(s) = self.runner.starting().find(|s| s.project == project) {
            return format!("{}  {}", status(l, "starting"), s.name);
        }
        if let Some(run) = self.runner.project(project) {
            return format!("{}  {}", status(l, run.state), run.title);
        }
        match self.recent.iter().find(|r| r["project"] == project) {
            Some(r) => format!("{}  {}", status(l, field(r, "state")), field(r, "title")),
            None => String::new(),
        }
    }
    fn logs(&self, id: &str) -> Vec<(usize, String)> {
        self.runner
            .get(id)
            .map(|r| r.tail.lines().cloned().collect())
            .unwrap_or_default()
    }
    fn total(&self, id: &str) -> usize {
        self.runner
            .get(id)
            .and_then(|r| r.tail.lines().next_back())
            .map_or(0, |l| l.0)
    }
}

fn item(title: &str, op: Op) -> (String, Action) {
    (title.into(), Action::Manage(op))
}

impl Deck<'_> {
    pub(super) fn poll_jobs(&mut self) -> Result<bool> {
        let db = self.old.db;
        if self
            .control
            .tick
            .is_some_and(|t| t.elapsed() < Duration::from_millis(80))
        {
            return Ok(false);
        }
        self.control.tick = Some(Instant::now());
        let pending = self.control.runner.launching();
        let dirty = self.control.runner.poll(db)?;
        let n = self.control.runner.busy();
        let finished = self.control.last_busy != n || pending != self.control.runner.launching();
        if finished {
            self.control.last_busy = n;
            self.control.recent = tasks::history(db)?;
            if self.view.zone != Zone::Feed {
                self.events = ws::events(db)?;
            }
        }
        if self.control.quit && self.modal.is_none() {
            if n == 0 {
                self.control.quit = false;
                self.direct(Action::Quit)?;
                return Ok(true);
            }
            if let Some(r) = self.control.runner.runs.iter().find(|r| r.may_force()) {
                let id = r.id.clone();
                self.stop_verification(&id)?;
                return Ok(true);
            }
        }
        if self.view.page == Page::Monitor && (finished || (dirty && self.view.control.group == 0))
        {
            self.load_monitor()?;
        }
        Ok(finished || (dirty && matches!(self.view.page, Page::Monitor | Page::Projects)))
    }
    pub(super) fn quit_jobs(&mut self) {
        let mut lines = vec!["先请求任务正常退出。超时后逐项确认。".into()];
        for r in self.control.runner.runs.iter().filter(|r| r.live()) {
            lines.push(format!("{}    {}", r.title, r.work));
        }
        self.confirm("停止后退出", lines, Action::Manage(Op::Exit));
    }
    pub(super) fn cancel_quit(&mut self, action: Action) {
        if matches!(action, Action::Manage(Op::ApplyStop(_) | Op::Exit)) {
            self.control.quit = false;
        }
    }
    fn stop_verification(&mut self, id: &str) -> Result<()> {
        let r = self.control.runner.get(id).context("此任务只读")?;
        ensure!(r.live(), "任务已结束");
        let force = r.may_force();
        ensure!(r.state == "running" || force, "等待正常退出");
        let lines = vec![
            r.title.clone(),
            r.program.clone(),
            r.work.clone(),
            if force {
                "未响应。强制结束可能丢失未保存的内容。"
            } else {
                "请求当前任务正常退出。"
            }
            .into(),
        ];
        self.control.target = id.into();
        self.confirm(
            if force {
                "强制结束"
            } else {
                "停止任务"
            },
            lines,
            Action::Manage(Op::ApplyStop(force)),
        );
        Ok(())
    }
    pub(super) fn manage(&mut self, op: Op) -> Result<()> {
        use Op::*;
        let db = self.old.db;
        let id = self.id().to_owned();
        let l = self.old.look;
        match op {
            Group(n) => {
                self.view.control.group = n;
                self.view.zone = Zone::Main;
                self.reset_monitor()?;
            }
            Show => self.monitor_page("")?,
            Stop => self.stop_verification(&id)?,
            ApplyStop(force) => {
                if let Err(e) = self.control.runner.stop(db, &self.control.target, force) {
                    self.control.quit = false;
                    return Err(e);
                }
                self.reload_jobs()?;
            }
            Exit => {
                let ids = self
                    .control
                    .runner
                    .runs
                    .iter()
                    .filter(|r| r.live() && r.state == "running")
                    .map(|r| r.id.clone())
                    .collect::<Vec<_>>();
                for key in ids {
                    self.control.runner.stop(db, &key, false)?;
                }
                self.control.quit = true;
                self.reload_jobs()?;
                if self.view.page != Page::Monitor {
                    self.monitor_page("")?;
                }
            }
            CancelExit => self.control.quit = false,
            Follow => {
                if self.view.control.paused.is_none() {
                    self.hold_log();
                } else {
                    self.view.control.paused = None;
                    self.view.control.filter.clear();
                    self.view.scroll = 0;
                }
                self.view.zone = Zone::Side;
            }
            Find => self.form(Prompt::Manage(Input::LogSearch)),
            Mark => self.mark_log(),
            Jump(to) => self.jump_log(to),
            Inspect => {
                let lines = self.display_lines();
                if let Some((_, body)) = lines.get(self.log_position(lines.len())) {
                    self.old
                        .sheet(l.t("日志", "Log"), vec![body.clone()], None, None);
                }
            }
            Copy => {
                let lines = self.display_lines();
                let (_, line) = lines
                    .get(self.log_position(lines.len()))
                    .context("没有选中行")?;
                clipboard::copy(line)?;
                self.old.message = l.t("已复制", "Copied").into();
            }
            Reorder => {
                self.view.control.sort = (self.view.control.sort + 1) % 3;
                self.load_processes(true);
            }
            Status(s) => {
                ensure!(self.current()["kind"] == "project", "请选择项目");
                self.pending = self.current().clone();
                self.confirm(
                    &format!("设为{}", layout::status(l, s)),
                    vec![field(self.current(), "title").into()],
                    Action::Manage(ApplyStatus(s)),
                );
            }
            ApplyStatus(s) => {
                ensure!(
                    self.pending["id"] == id && self.pending["status"] == self.current()["status"],
                    "项目已变化"
                );
                ensure!(
                    db.prepare("SELECT 1 FROM records WHERE id=? AND kind='project' AND status=?")?
                        .exists([id.as_str(), field(&self.pending, "status")])?,
                    "请刷新项目后重试"
                );
                catalog::edit(db, "update", &json!({"id":id,"status":s}))?;
                self.refresh()?;
            }
            _ => self.task_settings(op)?,
        }
        Ok(())
    }
    fn reload_jobs(&mut self) -> Result<()> {
        self.control.last_busy = self.control.runner.busy();
        self.control.recent = tasks::history(self.old.db)?;
        if self.view.page == Page::Monitor {
            self.load_monitor()?;
        }
        Ok(())
    }
}
