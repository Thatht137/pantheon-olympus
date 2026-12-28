use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    pub id: String,
    pub project: String,
    pub role: String,
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: Vec<String>,
    pub log: String,
    pub revision: String,
}
impl Spec {
    pub fn empty(project: &str, role: &str) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            project: project.to_owned(),
            role: role.to_owned(),
            name: match role {
                "terminal" => "终端",
                "editor" => "编辑器",
                _ => "",
            }
            .into(),
            program: String::new(),
            args: vec![],
            cwd: String::new(),
            env: vec![],
            log: if role == "job" { "memory" } else { "off" }.into(),
            revision: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub spec: Spec,
    pub device: String,
    pub root: PathBuf,
    pub work: PathBuf,
    pub program: PathBuf,
    pub argv: Vec<String>,
    pub identity: String,
    pub trusted: bool,
}

pub(super) struct Guards {
    pub file: File,
    _dir: File,
    _root: File,
}

pub fn definitions(db: &Connection, project: &str) -> Result<Vec<Spec>> {
    let list = catalog::rows(
        db,
        "SELECT id,project,role,name,program,argv,cwd,variables,log,revision
        FROM task_definitions WHERE device=?1 AND project=?2 ORDER BY name COLLATE NOCASE,id",
        params![ws::device(), project],
    )?;
    list.into_iter()
        .map(|mut r| {
            r["args"] = serde_json::from_str(field(&r, "argv"))?;
            r["env"] = serde_json::from_str(field(&r, "variables"))?;
            Ok(serde_json::from_value(r)?)
        })
        .collect()
}

pub fn choices(db: &Connection, id: &str) -> Result<Vec<Value>> {
    catalog::rows(
        db,
        "SELECT path FROM project_paths WHERE record_id=?1
       UNION SELECT path FROM roots WHERE record_id=?1 ORDER BY path",
        [id],
    )
}

pub fn bind(db: &Connection, project: &str, path: &str) -> Result<()> {
    local(db)?;
    let tx = db.unchecked_transaction()?;
    ensure!(
        choices(&tx, project)?.iter().any(|r| r["path"] == path),
        "请选择已登记项目目录"
    );
    files::inventory::project_folder(&tx, Path::new(path))?;
    tx.execute(
        "INSERT OR REPLACE INTO project_devices VALUES(?,?,?)",
        params![project, ws::device(), path],
    )?;
    tx.execute(
        "UPDATE project_state SET git_enabled=0 WHERE record_id=?",
        [project],
    )?;
    tx.execute("DELETE FROM task_trust WHERE task IN (SELECT id FROM task_definitions WHERE project=? AND device=?)",
        params![project,ws::device()])?;
    tx.commit()?;
    Ok(())
}

pub fn current(db: &Connection, project: &str, id: &str) -> Result<Spec> {
    definitions(db, project)?
        .into_iter()
        .find(|v| v.id == id)
        .context("本机未配置该任务")
}

fn check_text(s: &str) -> Result<()> {
    ensure!(
        !s.chars()
            .any(|c| c.is_control()
                || matches!(c, '\u{202e}' | '\u{202d}' | '\u{2066}'..='\u{2069}')),
        "配置含不可显示字符"
    );
    ensure!(
        !crate::tasks::log::sensitive(s),
        "请改用环境变量引用，勿在参数中填写凭证"
    );
    Ok(())
}

pub fn check_args(args: &[String]) -> Result<()> {
    for value in args {
        check_text(value)?;
    }
    Ok(())
}
fn validate(spec: &Spec) -> Result<()> {
    ensure!(
        Uuid::parse_str(&spec.id).is_ok()
            && !spec.name.trim().is_empty()
            && spec.name.chars().count() <= 80,
        "请填写任务名"
    );
    ensure!(
        matches!(spec.role.as_str(), "job" | "editor" | "terminal")
            && matches!(spec.log.as_str(), "memory" | "off"),
        "配置类型无效"
    );
    for s in [&spec.name, &spec.program, &spec.cwd]
        .into_iter()
        .chain(spec.args.iter())
    {
        check_text(s)?;
    }
    ensure!(
        spec.args.len() <= 128 && spec.env.len() <= 32,
        "参数或变量过多"
    );
    if spec.role != "job" {
        ensure!(
            spec.args.is_empty() && spec.env.is_empty() && spec.log == "off",
            "工具只能绑定程序"
        );
    }
    check_env(&spec.env)
}
pub fn check_env(names: &[String]) -> Result<()> {
    for name in names {
        let key = name.to_ascii_uppercase();
        ensure!(
            !key.is_empty()
                && key.len() <= 100
                && !key.starts_with(|c: char| c.is_ascii_digit())
                && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                && !["LD_", "DYLD_", "PYTHON", "COMPLUS_", "DOTNET_", "NODE_", "GIT_"]
                    .iter()
                    .any(|p| key.starts_with(p))
                && !matches!(
                    key.as_str(),
                    "PATH"
                        | "BASH_ENV"
                        | "ENV"
                        | "SHELLOPTS"
                        | "COMSPEC"
                        | "TMP"
                        | "TEMP"
                        | "TMPDIR"
                        | "HOME"
                        | "USERPROFILE"
                        | "SYSTEMROOT"
                        | "WINDIR"
                ),
            "变量名称无效或会改变启动环境"
        );
    }
    Ok(())
}

fn executable(spec: &Spec) -> Result<PathBuf> {
    let supplied = Path::new(&spec.program);
    ensure!(supplied.is_absolute(), "请选择可执行文件的绝对路径");
    files::validate_components(supplied)?;
    let program = files::normalized(supplied).context("本机程序不可用")?;
    files::validate_components(&program)?;
    let meta = std::fs::symlink_metadata(&program)?;
    ensure!(
        meta.is_file() && !files::platform::is_link(&meta),
        "需要本机程序文件"
    );
    #[cfg(windows)]
    ensure!(
        program
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe")),
        "请选择 exe 文件"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode();
        ensure!(mode & 0o111 != 0 && mode & 0o6000 == 0, "权限不适用");
    }
    Ok(program)
}

pub(super) fn inspect(db: &Connection, spec: &Spec) -> Result<(Preview, Guards)> {
    local(db)?;
    validate(spec)?;
    let root = ws::project_folder(db, &spec.project)?;
    let work = if spec.cwd.trim().is_empty() {
        root.clone()
    } else {
        let path = Path::new(&spec.cwd);
        ensure!(path.is_absolute(), "工作目录应为绝对路径");
        let dir = files::trusted_directory(path).context("工作目录不可用")?;
        ensure!(files::in_scope(&dir, &root), "工作目录应位于当前项目");
        dir
    };
    let program = executable(spec)?;
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        options
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(&program)?;
    ensure!(
        file.metadata()?.is_file() && !files::platform::is_link(&file.metadata()?),
        "本机程序已变更"
    );
    let dir = files::platform::guard_directory(&work)?;
    let folder = files::platform::guard_directory(&root)?;
    let device = ws::device();
    let mut hash = Sha256::new();
    let paths = [&program, &root, &work];
    let mut version = vec![];
    for file in [&file, &folder, &dir] {
        version.push(files::platform::fingerprint(file)?);
    }
    hash.update(serde_json::to_vec(&(&device, spec, paths, version))?);
    let mut buf = [0; 65536];
    let mut stream = &file;
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let identity = format!("{:x}", hash.finalize());
    let trusted = db
        .prepare("SELECT 1 FROM task_trust WHERE task=? AND identity=?")?
        .exists([&spec.id, &identity])?;
    let argv = if spec.role == "editor" {
        vec![work.to_str().context("项目目录名无效")?.into()]
    } else {
        spec.args.clone()
    };
    Ok((
        Preview {
            spec: spec.clone(),
            device,
            root,
            work,
            program,
            argv,
            identity,
            trusted,
        },
        Guards {
            file,
            _root: folder,
            _dir: dir,
        },
    ))
}

pub fn preview(db: &Connection, spec: &Spec) -> Result<Preview> {
    ensure!(
        current(db, &spec.project, &spec.id)? == *spec,
        "配置已更改，请重新预览"
    );
    Ok(inspect(db, spec)?.0)
}
pub fn review(db: &Connection, spec: &Spec) -> Result<Preview> {
    Ok(inspect(db, spec)?.0)
}

pub fn save(db: &Connection, expected: &Preview) -> Result<Spec> {
    let mut spec = expected.spec.clone();
    ensure!(inspect(db, &spec)?.0 == *expected, "配置或目录已变化");
    let tx = db.unchecked_transaction()?;
    let old = definitions(&tx, &spec.project)?
        .into_iter()
        .find(|r| r.id == spec.id);
    match old {
        None => ensure!(spec.revision.is_empty(), "任务已移除"),
        Some(old) => ensure!(
            old.revision == spec.revision && old.role == spec.role,
            "任务已被修改"
        ),
    };
    ensure!(!running(&tx, &spec.id)?, "运行中不能改配置");
    let project = &spec.project;
    let device = ws::device();
    let name = spec.name.trim().to_owned();
    let revision = Uuid::new_v4().to_string();
    tx.execute("INSERT INTO task_definitions(id,project,device,role,name,program,argv,cwd,variables,log,revision)
       VALUES(?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name,program=excluded.program,
       argv=excluded.argv,cwd=excluded.cwd,variables=excluded.variables,log=excluded.log,revision=excluded.revision
       WHERE task_definitions.device=excluded.device AND task_definitions.project=excluded.project",
       params![spec.id,project,device,spec.role,name,spec.program,serde_json::to_string(&spec.args)?,spec.cwd,
        serde_json::to_string(&spec.env)?,spec.log,revision]).context("本机任务名已被使用或配置无效")?;
    ensure!(tx.changes() == 1, "配置不属于本机");
    tx.execute("DELETE FROM task_trust WHERE task=?", [&spec.id])?;
    tx.commit()?;
    spec.revision = revision;
    spec.name = name;
    Ok(spec)
}
pub fn revoke(db: &Connection, spec: &Spec, remove: bool) -> Result<()> {
    local(db)?;
    let tx = db.unchecked_transaction()?;
    ensure!(
        current(&tx, &spec.project, &spec.id)? == *spec,
        "配置已变化"
    );
    tx.execute("DELETE FROM task_trust WHERE task=?", [&spec.id])?;
    if remove {
        ensure!(!running(&tx, &spec.id)?, "任务仍在运行");
        tx.execute("DELETE FROM task_definitions WHERE id=?", [&spec.id])?;
    }
    tx.commit()?;
    Ok(())
}
