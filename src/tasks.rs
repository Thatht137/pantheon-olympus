use crate::{catalog, db, files, workspace as ws};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{
    fs::File,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use uuid::Uuid;
mod config;
mod log;
#[cfg(test)]
pub(crate) mod tests;
pub use config::{
    bind, check_args, check_env, choices, definitions, preview, review, revoke, save, Preview, Spec,
};
use log::Tail;

fn field<'a>(r: &'a Value, k: &str) -> &'a str {
    r[k].as_str().unwrap_or("")
}
fn local(db: &Connection) -> Result<()> {
    ensure!(
        ws::preference(db, "mode")?.as_deref() == Some("local")
            && !db.is_readonly(rusqlite::DatabaseName::Main)?,
        "需要可写的私人工作区"
    );
    Ok(())
}

fn running(db: &Connection, id: &str) -> Result<bool> {
    Ok(db
        .prepare(
            "SELECT 1 FROM task_runs WHERE task=? AND state IN ('starting','running','stopping')",
        )?
        .exists([id])?)
}

fn lease(db: &Connection, id: &str) -> Result<Option<File>> {
    let Some(dir) = db
        .path()
        .filter(|s| !s.is_empty())
        .and_then(|s| Path::new(s).parent())
    else {
        return Ok(None);
    };
    let path = dir.join(format!("job-{}.lock", Uuid::parse_str(id)?));
    db::safe_path(&path)?;
    let f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    f.try_lock().context("此配置已在其他窗口运行")?;
    Ok(Some(f))
}

pub fn recover(db: &Connection) -> Result<()> {
    if db::is_demo(db) {
        return Ok(());
    }
    let pending=catalog::rows(db,"SELECT id,task FROM task_runs WHERE device=? AND state IN ('starting','running','stopping')",[ws::device()])?;
    for row in pending {
        if let Ok(_lease) = lease(db, field(&row, "task")) {
            db.execute("UPDATE task_runs SET state='unknown' WHERE id=? AND state IN ('starting','running','stopping')",[field(&row,"id")])?;
        }
    }
    Ok(())
}

pub fn history(db: &Connection) -> Result<Vec<Value>> {
    catalog::rows(
        db,
        "SELECT t.id,t.task,t.project,t.name AS title,t.state,t.launched,t.finished,t.code,
      r.title AS project_name FROM task_runs t LEFT JOIN records r ON r.id=t.project
      WHERE t.device=? ORDER BY t.rowid DESC LIMIT 128",
        [ws::device()],
    )
}

#[cfg(windows)]
fn console(cmd: &Command) -> Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr::null};
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            CreateProcessW, CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION,
            STARTUPINFOW,
        },
    };
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let program = wide(cmd.get_program());
    let cwd = wide(cmd.get_current_dir().context("缺少终端目录")?.as_os_str());
    ensure!(cmd.get_args().len() == 0, "终端只接受目录");
    let mut argv = vec![b'"' as u16];
    argv.extend_from_slice(&program[..program.len() - 1]);
    argv.extend([b'"' as u16, 0]);
    let mut env = vec![];
    for (k, v) in cmd.get_envs() {
        if let Some(value) = v {
            env.extend(k.encode_wide());
            env.push(b'=' as u16);
            env.extend(wide(value));
        }
    }
    env.extend([0, 0]);
    // 原生窗口可能已脱离控制台，由新控制台分配标准句柄。
    let si = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    unsafe {
        if CreateProcessW(
            program.as_ptr(),
            argv.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT,
            env.as_ptr().cast(),
            cwd.as_ptr(),
            &si,
            &mut pi,
        ) == 0
        {
            anyhow::bail!(
                "终端未启动，系统错误 {}",
                std::io::Error::last_os_error()
                    .raw_os_error()
                    .unwrap_or_default()
            );
        }
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
    Ok(())
}

fn open_tool(mut cmd: Command, role: &str) -> Result<()> {
    #[cfg(windows)]
    if role == "terminal" {
        return console(&cmd);
    }
    #[cfg(not(windows))]
    let _ = role;
    let mut tool = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            anyhow::anyhow!(
                "本机工具未启动，系统错误 {}",
                e.raw_os_error().unwrap_or_default()
            )
        })?;
    std::thread::spawn(move || {
        let _ = tool.wait();
    });
    Ok(())
}

fn executable(plan: &Preview, hold: &config::Guards) -> Result<(Command, Vec<String>)> {
    let job = plan.spec.role == "job";
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        ensure!(hold.file.metadata()?.is_file(), "程序已变化");
        let mut p = Command::new(&plan.program);
        if job {
            p.creation_flags(CREATE_NO_WINDOW);
        }
        p
    };
    #[cfg(unix)]
    let mut cmd = {
        use std::os::{fd::AsRawFd, unix::process::CommandExt};
        let mut p = Command::new(format!("/proc/self/fd/{}", hold.file.as_raw_fd()));
        p.arg0(&plan.program);
        p
    };
    cmd.current_dir(&plan.work).args(&plan.argv).env_clear();
    for key in [
        "SYSTEMROOT",
        "WINDIR",
        "TMP",
        "TEMP",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "TZ",
    ] {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
    if !job {
        for key in [
            "HOME",
            "USER",
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "USERNAME",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
            "XAUTHORITY",
            "DBUS_SESSION_BUS_ADDRESS",
            "PATH",
            "TERM",
            "SHELL",
        ] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
    }
    let mut secrets = vec![];
    for key in &plan.spec.env {
        let value = std::env::var(key).context("缺少引用的环境变量")?;
        ensure!(
            !value.is_empty() && !value.contains(['\r', '\n']),
            "变量不可用"
        );
        cmd.env(key, &value);
        secrets.push(value);
    }
    if job {
        cmd.stdin(Stdio::piped());
        if plan.spec.log == "memory" {
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        } else {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    Ok((cmd, secrets))
}

fn approved(
    db: &Connection,
    plan: &Preview,
    confirm: bool,
    remember: bool,
) -> Result<config::Guards> {
    local(db)?;
    let spec = &plan.spec;
    let current = config::current(db, &spec.project, &spec.id)?;
    let (next, hold) = config::inspect(db, &current)?;
    ensure!(next == *plan, "配置、目录、程序或授权已变化，请重新预览");
    ensure!(confirm || (next.trusted && !remember), "尚未确认启动");
    ensure!(!running(db, &spec.id)?, "任务已经在运行");
    Ok(hold)
}

pub struct Run {
    pub id: String,
    pub project: String,
    pub title: String,
    pub task: String,
    pub state: &'static str,
    pub work: String,
    pub program: String,
    pub tail: Tail,
    pub code: Option<i32>,
    pub started: i64,
    child: Option<Child>,
    lease: Option<File>,
    stopped: Option<Instant>,
    #[cfg(target_os = "linux")]
    handle: Option<std::os::fd::OwnedFd>,
}
impl Run {
    pub fn live(&self) -> bool {
        self.child.is_some()
    }
    pub fn may_force(&self) -> bool {
        self.live()
            && self.state == "stopping"
            && self
                .stopped
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(3))
    }
    fn poll(&mut self, db: &Connection) -> Result<bool> {
        let changed = self.tail.poll();
        let Some(child) = self.child.as_mut() else {
            return Ok(changed);
        };
        let status = match child.try_wait() {
            Ok(Some(code)) => code,
            Ok(None) => return Ok(changed),
            Err(_) => {
                self.state = "unknown";
                db.execute(
                    "UPDATE task_runs SET state='unknown' WHERE id=?",
                    [&self.id],
                )?;
                self.child = None;
                self.lease = None;
                return Ok(true);
            }
        };
        self.code = status.code();
        self.state = if self.stopped.is_some() {
            "stopped"
        } else if status.success() {
            "finished"
        } else {
            "failed"
        };
        db.execute(
            "UPDATE task_runs SET state=?,code=?,finished=unixepoch() WHERE id=?",
            params![self.state, self.code, self.id],
        )?;
        self.child = None;
        self.lease = None;
        #[cfg(target_os = "linux")]
        {
            self.handle = None;
        }
        ws::activity(db, "TASK", &self.project, &self.title, self.state)?;
        Ok(true)
    }
    pub fn info(&self) -> Value {
        json!({"id":self.id,"title":self.title,"task":self.task,"project":self.project,"state":self.state,
           "launched":self.started,"code":self.code,"path":self.work,"program":self.program})
    }
}

type Launched = Option<(Child, Tail)>;

enum Request {
    Task {
        id: String,
        plan: Box<Preview>,
        lease: Option<File>,
        remember: bool,
    },
    File {
        project: String,
        path: String,
        action: &'static str,
    },
}
struct Opening {
    request: Request,
    touched: i64,
    worker: std::thread::JoinHandle<Result<Launched>>,
}

fn last_touch(db: &Connection) -> Result<i64> {
    Ok(db.query_row(
        "SELECT coalesce(max(touched),0) FROM work_context WHERE device=?",
        [ws::device()],
        |r| r.get(0),
    )?)
}

fn failed_launch(db: &Connection, id: &str) -> Result<()> {
    if !id.is_empty() {
        db.execute("UPDATE task_runs SET state='failed',finished=unixepoch() WHERE id=? AND state='starting'",[id])?;
    }
    Ok(())
}

#[derive(Default)]
pub struct Runner {
    pub runs: Vec<Run>,
    pending: Vec<Opening>,
}
impl Runner {
    pub fn launching(&self) -> usize {
        self.pending.len()
    }
    pub fn starting(&self) -> impl Iterator<Item = &Spec> {
        self.pending.iter().filter_map(|p| match &p.request {
            Request::Task { plan, .. } => Some(&plan.spec),
            _ => None,
        })
    }
    pub fn open_path(
        &mut self,
        db: &Connection,
        location: files::OpenPath,
        project: &str,
        path: &str,
        action: &'static str,
    ) -> Result<()> {
        ensure!(!self.pending.iter().any(|v|matches!(&v.request,Request::File{project:id,path:p,..} if id==project && p==path)),"正在打开");
        let touched = last_touch(db)?;
        let worker = std::thread::Builder::new().spawn(move || {
            location.open()?;
            Ok(None)
        })?;
        self.pending.push(Opening {
            request: Request::File {
                project: project.into(),
                path: path.into(),
                action,
            },
            touched,
            worker,
        });
        Ok(())
    }
    pub fn busy(&self) -> usize {
        self.pending.len() + self.runs.iter().filter(|r| r.live()).count()
    }
    pub fn get(&self, id: &str) -> Option<&Run> {
        self.runs.iter().find(|r| r.id == id)
    }
    pub fn project(&self, id: &str) -> Option<&Run> {
        self.runs
            .iter()
            .rev()
            .find(|r| r.project == id && r.live())
            .or_else(|| self.runs.iter().rev().find(|r| r.project == id))
    }
    pub fn poll(&mut self, db: &Connection) -> Result<bool> {
        let mut changed = false;
        while let Some(i) = self.pending.iter().position(|p| p.worker.is_finished()) {
            let item = self.pending.remove(i);
            self.finish_launch(db, item)?;
            changed = true;
        }
        for r in &mut self.runs {
            changed |= r.poll(db)?;
        }
        Ok(changed)
    }
    pub fn launch(
        &mut self,
        db: &Connection,
        plan: &Preview,
        confirm: bool,
        remember: bool,
    ) -> Result<String> {
        let spec = &plan.spec;
        ensure!(!self.starting().any(|s| s.id == spec.id), "正在启动");
        let hold = approved(db, plan, confirm, remember)?;
        let (mut cmd, secrets) = executable(plan, &hold)?;
        let lease = lease(db, &spec.id)?;
        let touched = last_touch(db)?;
        let role = spec.role.clone();
        let id = if role == "job" {
            let id = Uuid::new_v4().to_string();
            let tx = db.unchecked_transaction()?;
            ensure!(
                config::current(&tx, &spec.project, &spec.id)? == *spec,
                "配置已改变"
            );
            ensure!(
                !running(&tx, &spec.id)?
                    && !self.runs.iter().any(|r| r.live() && r.task == spec.id),
                "重复启动"
            );
            tx.execute("INSERT INTO task_runs(id,task,project,device,name,state,identity) VALUES(?,?,?,?,?,'starting',?)",
            params![id,spec.id,spec.project,plan.device,spec.name,plan.identity])?;
            tx.commit()?;

            id
        } else {
            String::new()
        };
        // 系统创建进程时仍持有程序和目录，主线程继续处理输入。
        let worker = std::thread::Builder::new().spawn(move || -> Result<Launched> {
            let _guard = hold;
            if role != "job" {
                open_tool(cmd, &role)?;
                return Ok(None);
            }
            let mut child = cmd.spawn().map_err(|e| {
                anyhow::anyhow!(
                    "未启动任务，系统错误 {}",
                    e.raw_os_error().unwrap_or_default()
                )
            })?;
            let tail = Tail::attach(&mut child, secrets);
            Ok(Some((child, tail)))
        });
        let worker = match worker {
            Ok(w) => w,
            Err(_) => {
                failed_launch(db, &id)?;
                anyhow::bail!("无法创建启动线程")
            }
        };
        self.pending.push(Opening {
            request: Request::Task {
                id: id.clone(),
                plan: Box::new(plan.clone()),
                lease,
                remember,
            },
            touched,
            worker,
        });
        Ok(id)
    }

    fn finish_launch(&mut self, db: &Connection, opening: Opening) -> Result<()> {
        let Opening {
            request,
            touched,
            worker,
        } = opening;
        let result = worker
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("启动线程中断")));
        let (id, plan, lease, remember) = match request {
            Request::File {
                project,
                path,
                action,
            } => {
                result?;
                if !project.is_empty() && touched == last_touch(db)? {
                    ws::remember(db, &project, "project", &path, action)?;
                }
                return Ok(());
            }
            Request::Task {
                id,
                plan,
                lease,
                remember,
            } => (id, plan, lease, remember),
        };
        let spec = &plan.spec;
        let opened = match result {
            Ok(v) => v,
            Err(e) => {
                failed_launch(db, &id)?;
                return Err(e);
            }
        };
        let action = if let Some((child, tail)) = opened {
            #[cfg(target_os = "linux")]
            let handle = {
                use std::os::fd::FromRawFd;
                let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id(), 0) as i32 };
                (raw >= 0).then(|| unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) })
            };
            if self.runs.len() >= 24 {
                if let Some(i) = self.runs.iter().position(|r| !r.live()) {
                    self.runs.remove(i);
                }
            }
            self.runs.push(Run {
                id: id.clone(),
                project: spec.project.clone(),
                title: spec.name.clone(),
                task: spec.id.clone(),
                state: "running",
                program: plan.program.display().to_string(),
                work: plan.work.display().to_string(),
                child: Some(child),
                lease,
                tail,
                code: None,
                started: chrono::Utc::now().timestamp(),
                stopped: None,
                #[cfg(target_os = "linux")]
                handle,
            });
            db.execute("UPDATE task_runs SET state='running' WHERE id=?", [&id])?;

            "RUN"
        } else {
            "TOOL"
        };
        if remember
            && config::current(db, &spec.project, &spec.id).is_ok_and(|s| s == *spec)
            && ws::project_folder(db, &spec.project).is_ok_and(|p| p == plan.root)
        {
            db.execute(
                "INSERT OR REPLACE INTO task_trust(task,identity) VALUES(?,?)",
                [&spec.id, &plan.identity],
            )?;
        }
        // 启动期间用户打开的文档优先。
        if touched == last_touch(db)? {
            ws::remember(db, &spec.project, "project", "", action)?;
        } else {
            ws::activity(db, action, &spec.project, &spec.name, "")?;
        }
        Ok(())
    }
    pub fn stop(&mut self, db: &Connection, id: &str, force: bool) -> Result<()> {
        local(db)?;
        let r = self
            .runs
            .iter_mut()
            .find(|r| r.id == id)
            .context("当前窗口不持有此任务")?;
        r.poll(db)?;
        ensure!(
            r.live()
                && db
                    .prepare(
                        "SELECT 1 FROM task_runs WHERE id=? AND task=? AND device=? AND state=?"
                    )?
                    .exists(params![id, r.task, ws::device(), r.state])?,
            "退出或身份已失效，未停止"
        );
        if force {
            ensure!(r.may_force(), "请先请求正常退出并等待");
            r.child.as_mut().unwrap().kill()?;
            return Ok(());
        }
        ensure!(r.state == "running", "已请求停止");
        r.child.as_mut().unwrap().stdin.take();
        #[cfg(target_os = "linux")]
        if let Some(handle) = &r.handle {
            use std::os::fd::AsRawFd;
            unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    handle.as_raw_fd(),
                    libc::SIGTERM,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                );
            }
        }
        r.stopped = Some(Instant::now());
        r.state = "stopping";
        db.execute("UPDATE task_runs SET state='stopping' WHERE id=?", [id])?;
        Ok(())
    }
}
