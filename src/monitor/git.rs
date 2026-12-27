use super::{label, now, DEMO_SOURCE, DEMO_TIME};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

struct Repository {
    project_id: String,
    title: String,
    path: PathBuf,
}

struct Head {
    branch: String,
    commit: Option<String>,
}

#[derive(Clone, Copy)]
enum Kind {
    File,
    Directory,
}

#[cfg(windows)]
fn local_drive(path: &Path) -> bool {
    use std::path::Prefix;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    let drive = [u16::from(letter), 58, 92, 0];
    matches!(unsafe { GetDriveTypeW(drive.as_ptr()) }, 2 | 3 | 6)
}

fn exists(path: &Path, kind: Kind) -> Result<bool> {
    ensure!(
        path.is_absolute() && !path.components().any(|c| c == Component::ParentDir),
        "拒绝非本地仓库路径"
    );
    #[cfg(windows)]
    ensure!(local_drive(path), "仅支持本地盘符");
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = match fs::symlink_metadata(part) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        ensure!(!meta.is_symlink(), "拒绝符号链接");
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                "拒绝目录联接和重解析点"
            );
        }
        if part == path && matches!(kind, Kind::File) {
            ensure!(meta.is_file(), "元数据必须为普通文件");
        } else {
            ensure!(meta.is_dir(), "仅支持独立 Git 工作树");
        }
    }
    Ok(true)
}

fn check_links(root: &Path, stop: &AtomicBool) -> Result<()> {
    let start = Instant::now();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        ensure!(!stop.load(Ordering::Relaxed), "已取消");
        for entry in fs::read_dir(dir)? {
            ensure!(!stop.load(Ordering::Relaxed), "已取消");
            ensure!(start.elapsed() < Duration::from_secs(10), "检查链接超时");
            let entry = entry?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                let metadata = entry.metadata()?;
                ensure!(
                    metadata.file_attributes() & 0x400 == 0,
                    "工作树含目录联接或重解析点"
                );
                if metadata.is_dir() {
                    pending.push(entry.path());
                }
            }
            #[cfg(target_os = "linux")]
            {
                let kind = entry.file_type()?;
                ensure!(!kind.is_symlink(), "对象库含符号链接");
                if kind.is_dir() {
                    pending.push(entry.path());
                }
            }
        }
    }
    Ok(())
}

fn read(path: &Path, limit: u64) -> Result<Option<String>> {
    if !exists(path, Kind::File)? {
        return Ok(None);
    }
    let mut value = String::new();
    File::open(path)?
        .take(limit + 1)
        .read_to_string(&mut value)?;
    ensure!(value.len() as u64 <= limit, "Git 元数据过大");
    Ok(Some(value))
}

fn valid_id(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn head(git: &Path) -> Result<Head> {
    let line = read(&git.join("HEAD"), 4096)?.context("找不到 HEAD")?;
    let value = line.trim_end();
    let Some(reference) = value.strip_prefix("ref: ") else {
        ensure!(valid_id(value), "无效的 HEAD");
        return Ok(Head {
            branch: "分离 HEAD".into(),
            commit: Some(value.to_string()),
        });
    };
    let branch = reference
        .strip_prefix("refs/heads/")
        .context("不支持非分支引用")?;
    ensure!(
        !branch.is_empty()
            && !branch.contains("..")
            && !branch.contains(['\\', ':', '?', '*', '[', '~', '^', ' '])
            && !branch.chars().any(char::is_control)
            && branch
                .split('/')
                .all(|s| !s.is_empty() && !s.starts_with('.') && !s.ends_with('.')),
        "分支路径无效"
    );
    let commit = if let Some(id) = read(&git.join(reference), 128)? {
        Some(id.trim_end().to_string())
    } else {
        read(&git.join("packed-refs"), 8 * 1024 * 1024)?.and_then(|refs| {
            refs.lines().find_map(|line| {
                let (hash, name) = line.split_once(' ')?;
                (name == reference).then(|| hash.to_string())
            })
        })
    };
    ensure!(commit.as_deref().is_none_or(valid_id), "分支提交号无效");
    Ok(Head {
        branch: label(branch),
        commit,
    })
}

fn under(path: &Path, base: &Path) -> bool {
    #[cfg(windows)]
    {
        let key = |p: &Path| {
            p.to_string_lossy()
                .trim_start_matches(r"\\?\")
                .to_lowercase()
        };
        Path::new(&key(path)).starts_with(key(base))
    }
    #[cfg(not(windows))]
    path.starts_with(base)
}

fn executable(roots: &[PathBuf]) -> Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    #[cfg(target_os = "linux")]
    let paths = [PathBuf::from("/usr/bin/git")];
    #[cfg(windows)]
    let paths = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .filter_map(|dir| {
            let lower = dir.to_string_lossy().replace('/', "\\").to_lowercase();
            let suffix = ["\\git\\cmd", "\\git\\bin", "\\git\\mingw64\\bin"]
                .iter()
                .find(|s| lower.trim_end_matches('\\').ends_with(**s))
                .copied()?;
            let base = match suffix {
                "\\git\\mingw64\\bin" => dir.parent()?.parent()?,
                _ => dir.parent()?,
            };
            Some(base.join("mingw64/bin/git.exe"))
        })
        .collect::<Vec<_>>();
    paths
        .into_iter()
        .find(|p| {
            exists(p, Kind::File).unwrap_or(false)
                && fs::canonicalize(p).is_ok_and(|path| {
                    (cwd.parent().is_none() || !under(&path, &cwd))
                        && !roots.iter().any(|root| under(&path, root))
                })
        })
        .context("找不到独立安装的 Git")
}

fn command(program: &Path, temp: &Path) -> Command {
    // 不继承 Git 配置、凭据、代理、跟踪日志或可执行搜索路径。
    let mut cmd = Command::new(program);
    cmd.env_clear()
        .current_dir(temp)
        .env("HOME", temp)
        .env("XDG_CONFIG_HOME", temp)
        .env("TMP", temp)
        .env("TEMP", temp)
        .env("TMPDIR", temp)
        .env("PATH", program.parent().expect("Git 绝对路径"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", temp.join("empty-config"))
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args([
            "--no-pager",
            "--no-replace-objects",
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "core.commitGraph=false",
            "-c",
            "submodule.recurse=false",
        ])
        .arg("-c")
        .arg(format!(
            "core.hooksPath={}",
            temp.join("disabled-hooks").display()
        ))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Some(system) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", system);
        }
        cmd.creation_flags(0x08000000);
    }
    cmd
}

fn output(cmd: &mut Command, limit: u64, stop: &AtomicBool) -> Result<Vec<u8>> {
    ensure!(!stop.load(Ordering::Relaxed), "已取消");
    let mut child = cmd.spawn().context("无法启动 Git")?;
    let stdout = child.stdout.take().context("Git 输出不可用")?;
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        stdout.take(limit + 1).read_to_end(&mut data)?;
        Ok::<_, io::Error>(data)
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if stop.load(Ordering::Relaxed) || started.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            ensure!(!stop.load(Ordering::Relaxed), "已取消");
            bail!("Git 查询超时");
        }
        thread::sleep(Duration::from_millis(15));
    };
    let data = reader
        .join()
        .map_err(|_| anyhow::anyhow!("Git 输出读取中断"))??;
    ensure!(data.len() as u64 <= limit, "Git 结果超过读取上限");
    ensure!(status.success(), "Git 无法读取工作树或对象");
    Ok(data)
}

fn counts(status: &[u8]) -> (usize, usize) {
    let mut changed = 0;
    let mut untracked = 0;
    for row in status.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        if row.starts_with(b"?? ") {
            untracked += 1;
        } else {
            changed += 1;
        }
    }
    (changed, untracked)
}

fn inspect(program: &Path, home: &Path, root: &Path, stop: &AtomicBool) -> Result<Value> {
    let git = root.join(".git");
    ensure!(exists(&git, Kind::Directory)?, "工作树离线或 .git 已移除");
    let objects = git.join("objects");
    ensure!(exists(&objects, Kind::Directory)?, "找不到对象库");
    let index = git.join("index");
    exists(&index, Kind::File)?;
    exists(&objects.join("pack"), Kind::Directory)?;
    for file in ["alternates", "http-alternates"] {
        ensure!(
            !exists(&objects.join("info").join(file), Kind::File)?,
            "拒绝外部对象库"
        );
    }
    // Windows Git 会进入目录联接；对象库中的链接也不能跨出授权根。
    #[cfg(windows)]
    check_links(root, stop)?;
    #[cfg(target_os = "linux")]
    check_links(&objects, stop)?;
    let Head { branch, commit } = head(&git)?;
    // 使用临时控制目录，工作树中的配置、过滤器和 hooks 不参与查询。
    let temp = tempfile::Builder::new()
        .prefix("git-read-")
        .tempdir_in(home)?;
    let control = temp.path();
    fs::create_dir(control.join("refs"))?;
    fs::write(
        control.join("HEAD"),
        commit
            .as_deref()
            .unwrap_or("ref: refs/heads/empty")
            .to_string()
            + "\n",
    )?;
    if commit.as_ref().is_some_and(|s| s.len() == 64) {
        fs::write(
            control.join("config"),
            "[core]\nrepositoryFormatVersion=1\n[extensions]\nobjectFormat=sha256\n",
        )?;
    }
    let query = || {
        let mut cmd = command(program, control);
        cmd.env("GIT_DIR", control)
            .env("GIT_WORK_TREE", root)
            .env("GIT_OBJECT_DIRECTORY", &objects)
            .env("GIT_INDEX_FILE", &index);
        cmd
    };
    let committed_at = if commit.is_some() {
        let date = output(
            query().args([
                "log",
                "-1",
                "--format=%cI",
                "--no-show-signature",
                "--no-notes",
                "--no-patch",
                "HEAD",
                "--",
            ]),
            128,
            stop,
        )?;
        Some(String::from_utf8(date)?.trim().to_string())
    } else {
        None
    };
    let status = output(
        query().args([
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--ignore-submodules=all",
            "--untracked-files=all",
        ]),
        4 * 1024 * 1024,
        stop,
    )?;
    let (modified, untracked) = counts(&status);
    let mut detail = vec![format!("分支 {branch}")];
    if let Some(id) = &commit {
        detail.push(format!("最近提交 {}", &id[..12]));
        detail.push(format!(
            "提交日期 {}",
            committed_at.as_deref().unwrap_or_default()
        ));
    } else {
        detail.push("尚无提交".to_string());
    }
    detail.push(format!("已修改 {modified}  未跟踪 {untracked}"));
    Ok(json!({
        "branch":branch,"commit":commit,"committed_at":committed_at,"modified":modified,
        "untracked":untracked,"state":"ready","detail":detail,
        "summary":format!("{branch}  修改 {modified}  未跟踪 {untracked}")
    }))
}

pub fn cached_repositories(db: &Connection) -> Result<Value> {
    let mut rows = Vec::new();
    if !crate::db::is_demo(db)
        && crate::workspace::preference(db, "history")?.as_deref() != Some("off")
    {
        let mut query=db.prepare("SELECT c.data,c.sampled FROM git_snapshot c
            JOIN project_state s ON s.record_id=c.project
            JOIN project_paths p ON p.record_id=c.project AND p.path=c.path
            LEFT JOIN project_devices d ON d.device=c.device AND d.project=c.project
            WHERE c.device=? AND p.is_git=1 AND s.git_enabled=1 AND (d.path IS NULL OR d.path=c.path)
            ORDER BY p.rowid")?;
        let mut iter = query.query([crate::workspace::device()])?;
        while let Some(r) = iter.next()? {
            if let Ok(mut row @ Value::Object(_)) =
                serde_json::from_str::<Value>(&r.get::<_, String>(0)?)
            {
                row["sampled"] = json!(r.get::<_, String>(1)?);
                row["cached"] = json!(true);
                rows.push(row);
            }
        }
    }
    Ok(json!({"rows":rows}))
}

pub fn remember_repositories(db: &Connection, snapshot: &Value) -> Result<()> {
    if crate::db::is_demo(db)
        || crate::workspace::preference(db, "history")?.as_deref() == Some("off")
    {
        return Ok(());
    }
    let Some(at) = snapshot["updated_at"].as_str() else {
        return Ok(());
    };
    let tx = db.unchecked_transaction()?;
    let device = crate::workspace::device();
    for row in snapshot["rows"].as_array().into_iter().flatten() {
        let (Some(project), Some(path)) = (row["project_id"].as_str(), row["path"].as_str()) else {
            continue;
        };
        if row["state"] != "ready" {
            continue;
        }
        tx.execute("INSERT OR REPLACE INTO git_snapshot(device,project,path,sampled,data)
            SELECT ?1,?2,?3,?4,?5 FROM project_paths p JOIN project_state s ON s.record_id=p.record_id
            LEFT JOIN project_devices d ON d.device=?1 AND d.project=s.record_id
            WHERE s.git_enabled=1 AND p.is_git=1 AND p.record_id=?2 AND p.path=?3 AND (d.path IS NULL OR d.path=p.path)",
            rusqlite::params![device,project,path,at,row.to_string()])?;
    }
    tx.commit()?;
    Ok(())
}

pub fn repositories(db: &Connection) -> Result<Value> {
    repositories_until(db, &AtomicBool::new(false))
}

pub fn repositories_until(db: &Connection, stop: &AtomicBool) -> Result<Value> {
    list(db, stop, false, None)
}
pub fn approved_repositories(
    db: &Connection,
    stop: &AtomicBool,
    progress: Option<&std::sync::mpsc::Sender<Value>>,
) -> Result<Value> {
    list(db, stop, true, progress)
}
fn list(
    db: &Connection,
    stop: &AtomicBool,
    approved: bool,
    progress: Option<&std::sync::mpsc::Sender<Value>>,
) -> Result<Value> {
    ensure!(!stop.load(Ordering::Relaxed), "已取消");
    if crate::db::is_demo(db) {
        return Ok(json!({
            "source":DEMO_SOURCE,"updated_at":DEMO_TIME,"demo":true,
            "rows":[{"title":"星桥仿真","path":"demo/starbridge","project_id":null,"branch":"main",
                "commit":"0123456789abcdef0123456789abcdef01234567","committed_at":"2025-12-01T09:00:00Z",
                "modified":2,"untracked":1,"state":"ready","summary":"main  修改 2  未跟踪 1",
                "detail":["分支 main","最近提交 0123456789ab","提交日期 2025-12-01T09:00:00Z","已修改 2  未跟踪 1","demo/starbridge"]}]
        }));
    }
    let mut stmt = db.prepare(
        "SELECT p.record_id,r.title,p.path FROM project_paths p
        LEFT JOIN roots a ON a.path=p.path AND a.record_id=p.record_id
        JOIN records r ON p.record_id=r.id WHERE p.is_git=1 AND
            NOT EXISTS(SELECT 1 FROM project_devices d WHERE d.device=?2 AND d.project=r.id AND d.path!=p.path) AND
            ((?1=0 AND a.id IS NOT NULL) OR (?1=1 AND EXISTS(
                SELECT 1 FROM project_state s WHERE s.record_id=r.id AND s.git_enabled=1)))
            ORDER BY r.title,p.path",
    )?;
    let repositories = stmt
        .query_map(
            rusqlite::params![approved, crate::workspace::device()],
            |row| {
                Ok(Repository {
                    project_id: row.get(0)?,
                    title: row.get(1)?,
                    path: PathBuf::from(row.get::<_, String>(2)?),
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut rows = Vec::new();
    if !repositories.is_empty() {
        // 先给出已授权工作树的分支，状态命令完成前不显示变更数。
        if let Some(tx) = progress {
            for repo in &repositories {
                ensure!(!stop.load(Ordering::Relaxed), "已取消");
                if let Ok(Head { branch, commit }) = head(&repo.path.join(".git")) {
                    let mut detail = vec![format!("分支 {branch}")];
                    if let Some(id) = &commit {
                        detail.push(format!("最近提交 {}", &id[..12]));
                    }
                    let _ = tx.send(json!({"project_id":repo.project_id, "path":repo.path,
                        "state":"head","branch":branch,"commit":commit,"detail":detail}));
                }
            }
        }
        let roots = db
            .prepare("SELECT path FROM roots UNION SELECT path FROM project_paths")?
            .query_map([], |r| r.get::<_, String>(0).map(PathBuf::from))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let program = executable(&roots);
        let home = db
            .path()
            .and_then(|s| Path::new(s).parent())
            .context("工作区目录不可用")?;
        for repo in repositories {
            ensure!(!stop.load(Ordering::Relaxed), "已取消");
            let result = match &program {
                Ok(path) => inspect(path, home, &repo.path, stop),
                Err(_) => Err(anyhow::anyhow!("找不到独立安装的 Git")),
            };
            let mut row = result.unwrap_or_else(|e| {
                json!({
                    "state":"unavailable","summary":"无法读取","detail":[label(&e.to_string())],
                    "branch":null,"commit":null,"committed_at":null,"modified":null,"untracked":null
                })
            });
            row["title"] = json!(repo.title);
            row["project_id"] = json!(repo.project_id);
            row["path"] = json!(repo.path);
            if let Some(detail) = row["detail"].as_array_mut() {
                detail.push(json!(repo.path));
            }
            if let Some(tx) = progress {
                let _ = tx.send(row.clone());
            }
            rows.push(row);
        }
    }
    Ok(json!({"source":"Git 本地工作树","updated_at":now(),"demo":false,"rows":rows}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    #[test]
    fn cancellation_stops_tree_and_command() -> Result<()> {
        let stop = AtomicBool::new(true);
        let temp = tempfile::tempdir()?;
        assert!(check_links(temp.path(), &stop).is_err());
        let mut cmd = Command::new(temp.path().join("not-started"));
        assert_eq!(
            output(&mut cmd, 1, &stop).unwrap_err().to_string(),
            "已取消"
        );
        assert!(repositories_until(&Connection::open_in_memory()?, &stop).is_err());
        Ok(())
    }

    #[test]
    fn branch_resolution_and_binary_status() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let git = temp.path();
        let hash = "0123456789abcdef0123456789abcdef01234567";
        fs::write(git.join("HEAD"), "ref: refs/heads/试验/分支\n")?;
        fs::write(
            git.join("packed-refs"),
            format!("{hash} refs/heads/试验/分支\n"),
        )?;
        let current = head(git)?;
        assert_eq!(current.branch, "试验/分支");
        assert_eq!(current.commit.as_deref(), Some(hash));
        fs::write(git.join("HEAD"), "ref: refs/heads/../../private\n")?;
        assert!(head(git).is_err());
        fs::write(git.join("HEAD"), hash)?;
        assert_eq!(head(git)?.branch, "分离 HEAD");
        assert_eq!(
            counts(b"?? with space\0 M changed\0D  deleted\0?? line\nbreak\0"),
            (2, 2)
        );
        Ok(())
    }

    #[test]
    fn status_isolated_from_configs_and_other_roots() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join("workspaces/sandbox");
        let project = temp.path().join("合成项目");
        let git = project.join(".git");
        fs::create_dir_all(&home)?;
        fs::create_dir_all(git.join("refs/heads"))?;
        fs::create_dir_all(git.join("objects/info"))?;
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n")?;
        fs::write(project.join("sample.txt"), "fixture")?;
        let db = Connection::open(home.join("olympus.sqlite"))?;
        crate::db::migrate(&db)?;
        db.execute(
            "INSERT INTO records(id,kind,title) VALUES('p','project','演示项目')",
            [],
        )?;
        for (id, path) in [("a", project.clone()), ("b", temp.path().join("无效仓库"))] {
            db.execute(
                "INSERT INTO roots(id,path,record_id) VALUES(?1,?2,'p')",
                params![id, path.to_str()],
            )?;
            db.execute(
                "INSERT INTO project_paths VALUES('p',?1,1)",
                [path.to_str()],
            )?;
        }
        db.execute("INSERT INTO project_paths VALUES('p','not-a-root',1)", [])?;
        let before = db.total_changes();
        let Ok(program) = executable(std::slice::from_ref(&project)) else {
            assert_eq!(repositories(&db)?["rows"][0]["state"], "unavailable");
            return Ok(());
        };
        let control = tempfile::tempdir_in(&home)?;
        let stop = AtomicBool::new(false);
        output(
            command(&program, control.path())
                .env("GIT_DIR", &git)
                .env("GIT_WORK_TREE", &project)
                .current_dir(&project)
                .args(["update-index", "--add", "--", "sample.txt"]),
            1024,
            &stop,
        )?;
        fs::write(git.join("config"),"[core]\nfsmonitor = forbidden-command\n[filter \"trap\"]\nclean = forbidden-command\nrequired = true\n[invalid\n")?;
        fs::write(project.join(".gitattributes"), "*.txt filter=trap\n")?;
        let index = fs::read(git.join("index"))?;
        let changed = fs::metadata(git.join("index"))?.modified()?;
        let value = repositories(&db)?;
        let rows = value["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        let row = rows
            .iter()
            .find(|r| r["state"] == "ready")
            .context("未能读取合成仓库")?;
        assert_eq!(row["branch"], "main");
        assert!(row["commit"].is_null());
        assert_eq!(row["modified"], 1);
        assert_eq!(row["untracked"], 1);
        assert!(rows.iter().any(|r| r["state"] == "unavailable"));
        assert_eq!(index, fs::read(git.join("index"))?);
        assert_eq!(changed, fs::metadata(git.join("index"))?.modified()?);
        assert_eq!(db.total_changes(), before);
        #[cfg(target_os = "linux")]
        {
            std::os::unix::fs::symlink(&home, git.join("objects/01"))?;
            assert!(check_links(&git.join("objects"), &stop).is_err());
        }
        #[cfg(windows)]
        if std::os::windows::fs::symlink_dir(&home, project.join("link")).is_ok() {
            assert!(check_links(&project, &stop).is_err());
        }
        fs::write(git.join("objects/info/alternates"), "../outside\n")?;
        assert!(inspect(&program, &home, &project, &stop).is_err());
        Ok(())
    }
}
