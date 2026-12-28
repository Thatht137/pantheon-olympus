use super::*;
use std::{fs, thread, time::Duration};
use tempfile::TempDir;
pub(crate) fn fixture() -> Result<(Connection, TempDir, Spec)> {
    let db = Connection::open_in_memory()?;
    db::migrate(&db)?;
    db.execute("INSERT INTO settings VALUES('mode','local')", [])?;
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("Board A 复测");
    fs::create_dir(&path)?;
    fs::write(path.join("test-only.marker"), b"olympus synthetic job")?;
    let record = catalog::edit(&db, "create", &json!({"kind":"project","title":"双峰实验"}))?;
    let project = field(&record, "id");
    db.execute(
        "INSERT INTO project_paths VALUES(?,?,0)",
        [project, path.to_str().unwrap()],
    )?;
    let mut spec = Spec::empty(project, "job");
    spec.name = "确定身份".into();
    spec.program = files::normalized(&std::env::current_exe()?)?
        .to_str()
        .unwrap()
        .into();
    spec.args = vec![
        "--exact".into(),
        "tasks::tests::synthetic_workload".into(),
        "--nocapture".into(),
        "--test-threads=1".into(),
    ];
    Ok((db, temp, spec))
}

#[test]
fn synthetic_workload() {
    use std::io::{self, Write};
    if !std::env::current_dir().unwrap().ends_with("Board A 复测")
        || fs::read("test-only.marker").unwrap_or_default() != b"olympus synthetic job"
    {
        return;
    }
    println!("采样 01\n[WARN] 波动\n采样 02\nERROR: 超量程\n采样 03");
    println!("OLY-RUN-READY");
    println!("password=only-synthetic");
    fs::write("execution-marker.txt", b"one").unwrap();
    if Path::new("long").exists() {
        #[cfg(unix)]
        unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_IGN);
        }
        println!("WAITING");
        io::stdout().flush().unwrap();
        thread::sleep(Duration::from_secs(12));
    } else if Path::new("gentle").exists() {
        io::stdout().flush().unwrap();
        let _ = io::stdin().read_line(&mut String::new());
    }
}
fn wait_until(runner: &mut Runner, db: &Connection, test: impl Fn(&Runner) -> bool) -> Result<()> {
    let launch = Instant::now();
    while runner.starting().next().is_some() {
        ensure!(
            launch.elapsed() < Duration::from_secs(180),
            "系统未完成启动"
        );
        runner.poll(db)?;
        thread::sleep(Duration::from_millis(20))
    }
    let start = Instant::now();
    loop {
        runner.poll(db)?;
        if test(runner) {
            return Ok(());
        }
        ensure!(start.elapsed() < Duration::from_secs(9), "未在时限内结束");
        thread::sleep(Duration::from_millis(20))
    }
}
fn tail(r: &Runner) -> String {
    r.runs
        .last()
        .unwrap()
        .tail
        .lines()
        .map(|v| v.1.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn config_and_launch_are_separate() -> Result<()> {
    let (db, _tmp, input) = fixture()?;
    let mut runner = Runner::default();
    let plan = review(&db, &input)?;
    let received = plan.work.join("execution-marker.txt");
    assert!(runner.launch(&db, &plan, true, false).is_err());
    let saved = save(&db, &plan)?;
    assert!(save(&db, &plan).is_err());
    let p = preview(&db, &saved)?;
    assert!(!received.exists());
    assert!(runner.launch(&db, &p, false, false).is_err());
    assert!(!received.exists());
    let id = runner.launch(&db, &p, true, true)?;
    assert_eq!(runner.launching(), 1);
    assert_eq!(history(&db)?[0]["state"], "starting");
    assert!(runner.stop(&db, &id, false).is_err());
    assert!(runner.launch(&db, &p, true, false).is_err());
    ws::remember(&db, &p.spec.project, "file", "next.txt", "OPEN")?;
    wait_until(&mut runner, &db, |r| {
        r.busy() == 0 && tail(r).contains("OLY-RUN-READY")
    })?;
    assert_eq!(runner.get(&id).unwrap().state, "finished");
    assert_eq!(
        db.query_row(
            "SELECT last_action FROM work_context WHERE object_id=?",
            [&p.spec.project],
            |r| r.get::<_, String>(0)
        )?,
        "OPEN"
    );
    assert!(tail(&runner).contains("[已遮盖]"));
    assert!(!tail(&runner).contains("only-synthetic"));
    assert_eq!(fs::read(received)?, b"one");
    assert_eq!(history(&db)?.len(), 1);
    let trusted = preview(&db, &saved)?;
    assert!(trusted.trusted);
    revoke(&db, &saved, false)?;
    assert!(runner.launch(&db, &trusted, false, false).is_err());
    let mut changed = saved.clone();
    changed.args.push("--help".into());
    let edited = save(&db, &review(&db, &changed)?)?;
    assert!(runner.launch(&db, &p, true, false).is_err());
    assert!(!preview(&db, &edited)?.trusted);
    revoke(&db, &edited, true)?;
    assert!(definitions(&db, &edited.project)?.is_empty());
    Ok(())
}

#[test]
fn failed_start_releases_task_without_trust() -> Result<()> {
    let (db, _temp, s) = fixture()?;
    let saved = save(&db, &review(&db, &s)?)?;
    let plan = preview(&db, &saved)?;
    db.execute("INSERT INTO task_runs(id,task,project,device,name,state,identity) VALUES('failed-start',?,?,?,?,'starting',?)",
        params![saved.id,saved.project,plan.device,saved.name,plan.identity])?;
    let mut runner = Runner::default();
    runner.pending.push(Opening {
        request: Request::Task {
            id: "failed-start".into(),
            plan: Box::new(plan),
            lease: None,
            remember: true,
        },
        touched: last_touch(&db)?,
        worker: thread::spawn(|| anyhow::bail!("启动失败")),
    });
    assert!(wait_until(&mut runner, &db, |r| r.busy() == 0).is_err());
    assert_eq!(runner.busy(), 0);
    assert_eq!(history(&db)?[0]["state"], "failed");
    assert!(!preview(&db, &saved)?.trusted);
    Ok(())
}

#[test]
fn identity_device_parameters_and_missing_directory() -> Result<()> {
    let (db, tmp, mut input) = fixture()?;
    let paths = choices(&db, &input.project)?;
    bind(&db, &input.project, field(&paths[0], "path"))?;
    let mut bad = input.clone();
    bad.args.push("--token=local-sample".into());
    assert!(review(&db, &bad).is_err());
    bad = input.clone();
    bad.env = vec!["PATH".into()];
    assert!(review(&db, &bad).is_err());
    bad = input.clone();
    bad.cwd = tmp.path().to_str().unwrap().into();
    assert!(review(&db, &bad).is_err());
    let duplicate = tmp.path().join("bench.exe");
    fs::copy(&input.program, &duplicate)?;
    input.program = duplicate.to_str().unwrap().into();
    let saved = save(&db, &review(&db, &input)?)?;
    let plan = preview(&db, &saved)?;
    fs::write(&duplicate, b"changed in test")?;
    let mut runner = Runner::default();
    assert!(runner.launch(&db, &plan, true, false).is_err());
    assert_eq!(runner.busy(), 0);
    fs::rename(&plan.work, tmp.path().join("Moved"))?;
    assert!(preview(&db, &saved).is_err());
    assert!(runner.launch(&db, &plan, true, false).is_err());
    db.execute("UPDATE task_definitions SET device='other'", [])?;
    assert!(definitions(&db, &saved.project)?.is_empty());
    Ok(())
}

#[test]
fn only_owned_child_can_be_stopped() -> Result<()> {
    let (db, _tmp, s) = fixture()?;
    let saved = save(&db, &review(&db, &s)?)?;
    let plan = preview(&db, &saved)?;
    fs::write(plan.work.join("gentle"), "synthetic")?;
    let mut runner = Runner::default();
    let id = runner.launch(&db, &plan, true, false)?;
    wait_until(&mut runner, &db, |r| tail(r).contains("OLY-RUN-READY"))?;
    let mut other = Runner::default();
    assert!(other.launch(&db, &plan, true, false).is_err());
    assert!(other.stop(&db, &id, false).is_err());
    assert!(runner.stop(&db, "unknown", false).is_err());
    assert!(runner.stop(&db, &id, true).is_err());
    db.execute("UPDATE task_runs SET state='unknown'", [])?;
    assert!(runner.stop(&db, &id, false).is_err());
    db.execute("UPDATE task_runs SET state='running'", [])?;
    runner.stop(&db, &id, false)?;
    wait_until(&mut runner, &db, |r| r.busy() == 0)?;
    assert_eq!(runner.get(&id).unwrap().state, "stopped");
    assert!(runner.stop(&db, &id, true).is_err());
    Ok(())
}

#[test]
fn unresponsive_child_needs_a_second_request() -> Result<()> {
    let (db, _tmp, s) = fixture()?;
    let spec = save(&db, &review(&db, &s)?)?;
    let plan = preview(&db, &spec)?;
    fs::write(plan.work.join("long"), "synthetic")?;
    let mut runner = Runner::default();
    let id = runner.launch(&db, &plan, true, false)?;
    wait_until(&mut runner, &db, |r| tail(r).contains("WAITING"))?;
    runner.stop(&db, &id, false)?;
    assert!(runner.stop(&db, &id, true).is_err());
    wait_until(&mut runner, &db, |r| r.get(&id).unwrap().may_force())?;
    assert!(runner.get(&id).unwrap().live());
    runner.stop(&db, &id, true)?;
    wait_until(&mut runner, &db, |r| r.busy() == 0)?;
    Ok(())
}

#[test]
fn dead_lease_does_not_start_again() -> Result<()> {
    let (db, _tmp, s) = fixture()?;
    db.execute("INSERT INTO task_runs(id,device,project,task,name,state,identity) VALUES('stale',?,?,?,'x','running','old')",
        params![ws::device(),s.project,s.id])?;
    recover(&db)?;
    let past = history(&db)?;
    assert_eq!(past[0]["state"], "unknown");
    assert_eq!(past.len(), 1);
    assert_eq!(Runner::default().busy(), 0);
    Ok(())
}

#[test]
fn device_root_stays_explicit_and_leased() -> Result<()> {
    let (src, temp, s) = fixture()?;
    let home = temp.path().join("workspaces/isolated");
    fs::create_dir_all(&home)?;
    let db_path = home.join("olympus.sqlite");
    src.backup(rusqlite::DatabaseName::Main, &db_path, None)?;
    let db = Connection::open(&db_path)?;
    let other = Connection::open(&db_path)?;
    let first = ws::project_folder(&db, &s.project)?;
    let second = files::normalized(temp.path())?.join("secondary");
    fs::create_dir(&second)?;
    let alt = second.to_str().unwrap();
    db.execute(
        "INSERT INTO project_paths VALUES(?,?,0)",
        [s.project.as_str(), alt],
    )?;
    let saved = save(&db, &review(&db, &s)?)?;
    let initial = preview(&db, &saved)?;
    let mut r = Runner::default();
    fs::write(first.join("gentle"), "only self")?;
    let id = r.launch(&db, &initial, true, true)?;
    recover(&other)?;
    assert_eq!(history(&other)?[0]["state"], "starting");
    assert!(Runner::default()
        .launch(&other, &preview(&other, &saved)?, true, false)
        .is_err());
    wait_until(&mut r, &db, |r| tail(r).contains("OLY-RUN-READY"))?;
    recover(&other)?;
    assert_eq!(history(&other)?[0]["state"], "running");
    r.stop(&db, &id, false)?;
    wait_until(&mut r, &db, |r| r.busy() == 0)?;
    let auth = preview(&db, &saved)?;
    assert!(auth.trusted);
    bind(&db, &s.project, alt)?;
    assert!(!preview(&db, &saved)?.trusted);
    assert!(r.launch(&db, &auth, false, false).is_err());
    assert_eq!(ws::project_folder(&db, &s.project)?, second);
    fs::rename(&second, temp.path().join("offline"))?;
    assert!(first.is_dir());
    assert!(ws::project_folder(&db, &s.project).is_err());
    assert!(preview(&db, &saved).is_err());
    Ok(())
}

#[test]
fn no_capability_in_demo_or_read_only_copy() -> Result<()> {
    let (db, tmp, s) = fixture()?;
    let snap = tmp.path().join("snapshot.db");
    db.backup(rusqlite::DatabaseName::Main, &snap, None)?;
    let readonly = Connection::open_with_flags(&snap, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    assert!(review(&readonly, &s).is_err());
    db.execute("UPDATE settings SET value='demo' WHERE key='mode'", [])?;
    assert!(review(&db, &s).is_err());
    assert!(bind(&db, &s.project, "").is_err());
    Ok(())
}
