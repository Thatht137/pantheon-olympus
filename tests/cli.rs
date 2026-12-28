use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output, Stdio},
};
use tempfile::TempDir;

struct Lab(TempDir);
impl Lab {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn root(&self) -> PathBuf {
        self.0.path().join("workspaces")
    }
    fn run(&self, workspace: &str, args: &[&str]) -> Output {
        Command::new(
            std::env::var_os("OLYMPUS_TEST_EXE")
                .unwrap_or_else(|| env!("CARGO_BIN_EXE_olympus").into()),
        )
        .current_dir(self.0.path())
        .env("OLYMPUS_HOME", self.root())
        .args(["--workspace", workspace, "--json"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
    }
    fn check(&self, workspace: &str, args: &[&str], code: i32) -> Value {
        let out = self.run(workspace, args);
        assert_eq!(
            out.status.code(),
            Some(code),
            "{args:?} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn ok(&self, workspace: &str, args: &[&str]) -> Value {
        self.check(workspace, args, 0)
    }
}

#[test]
fn first_run_and_boundaries() {
    let lab = Lab::new();
    lab.ok("scratch", &["init"]);
    assert_eq!(
        lab.check("scratch", &["search", ""], 3),
        serde_json::json!([])
    );
    assert!(!lab.root().join("demo").exists());
    assert!(!lab.root().join("personal").exists());
    for name in ["../bad", "D:outside", "Demo", "a/b", "..", "nul"] {
        assert!(!lab.run(name, &["init"]).status.success());
    }
    let private = lab.0.path().join("hidden");
    fs::create_dir(&private).unwrap();
    assert!(!lab.run("demo", &["register", "hidden"]).status.success());
    assert!(!lab.run("demo", &["scan"]).status.success());
    fs::create_dir(lab.0.path().join(".git")).unwrap();
    assert!(!lab.run("git", &["init"]).status.success());
    assert!(!lab.root().join("git").exists());
}

#[test]
fn demo_stories_are_traceable() {
    let lab = Lab::new();
    let q = "星桥 type:award year:2025";
    let hits = lab.ok("demo", &["search", q]);
    assert_eq!(hits.as_array().unwrap().len(), 1);
    let id = hits[0]["id"].as_str().unwrap();
    let award = lab.ok("demo", &["show", id]);
    assert_eq!(award["files"][0]["text_state"], "正文未索引");
    assert_eq!(award["files"][0]["path"], "demo/001.bmp");
    assert!(award["neighbors"].to_string().contains("光桥"));
    assert!(award["evidence"].to_string().contains("小岚"));
    for name in ["tree", "museum", "timeline", "graph"] {
        let view = lab.ok("demo", &["view", name, q, "--selected", id]);
        assert!(
            view.as_array().unwrap().iter().any(|v| v["id"] == id),
            "{name}"
        );
    }
    let report = lab.ok("demo", &["ask", "我有哪些国奖"]);
    assert_eq!(report["verified"][0]["id"], id);
    assert!(!report["verified"][0]["citations"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(report["pending"].as_array().unwrap().len(), 1);
    lab.check("demo", &["search", "远帆 year:2024"], 3);
    let exp = lab.ok("demo", &["search", "示波器 status:paused"]);
    let related = lab.ok("demo", &["neighbors", exp[0]["id"].as_str().unwrap()]);
    assert!(related.to_string().contains("青岚"));
    assert!(related.to_string().contains("弱光"));
    assert!(!award.to_string().contains(lab.0.path().to_str().unwrap()));
}

#[test]
fn synthetic_scan_backup_and_cancellation() {
    let lab = Lab::new();
    let dir = lab.0.path().join("样例");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("001.txt"), "示波器\n唯一记号-9d033").unwrap();
    fs::write(dir.join("002.txt"), "示波器\n唯一记号-9d033").unwrap();
    fs::write(dir.join(".env"), "DO_NOT_INDEX").unwrap();
    lab.ok("sandbox", &["init"]);
    let project = lab.ok("sandbox", &["register", "样例"]);
    let pid = project["id"].as_str().unwrap();
    fs::create_dir(lab.0.path().join("第二项目目录")).unwrap();
    lab.ok("sandbox", &["register", "第二项目目录", "--project", pid]);
    assert_eq!(
        lab.ok("sandbox", &["show", pid])["roots"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let scan = lab.ok("sandbox", &["scan"]);
    assert_eq!(scan["processed"], 2);
    assert_eq!(lab.ok("sandbox", &["scan"])["unchanged"], 2);
    let hits = lab.ok("sandbox", &["search", "示波器 type:file"]);
    assert_eq!(hits.as_array().unwrap().len(), 1);
    lab.check("sandbox", &["search", "DO_NOT_INDEX"], 3);
    lab.check("demo", &["search", "唯一记号-9d033"], 3);
    let result = lab.check("sandbox", &["move", "样例/001.txt", "样例/003.txt"], 6);
    assert_eq!(result["cancelled"], true);
    assert!(!dir.join("003.txt").exists());
    assert_eq!(
        fs::read_to_string(dir.join("001.txt")).unwrap(),
        "示波器\n唯一记号-9d033"
    );
    let backup = lab.ok("sandbox", &["backup"]);
    let path = backup["backup"].as_str().unwrap();
    lab.ok("restored", &["restore", path]);
    assert_eq!(hits, lab.ok("restored", &["search", "示波器 type:file"]));
    assert!(!lab.run("restored", &["restore", path]).status.success());
    assert!(!lab.run("demo", &["restore", path]).status.success());
}

#[test]
fn inventory_is_metadata_only_and_isolated() {
    let lab = Lab::new();
    let shelf = lab.0.path().join("星桥试验");
    fs::create_dir(&shelf).unwrap();
    fs::write(shelf.join("照片001.txt"), "NOT_INDEXED_CONTENT").unwrap();
    fs::write(shelf.join("照片002.txt"), "NOT_INDEXED_CONTENT").unwrap();
    let path = shelf.to_str().unwrap();
    lab.ok("local", &["init"]);
    let indexed = lab.ok("local", &["inventory", "add", path]);
    assert_eq!(indexed["files"], 2);
    let page = lab.ok(
        "local",
        &["inventory", "find", "照片", "--offset", "1", "--limit", "1"],
    );
    assert_eq!(page["total"], 2);
    assert_eq!(page["rows"].as_array().unwrap().len(), 1);
    assert_eq!(
        lab.ok("local", &["inventory", "find", "NOT_INDEXED_CONTENT"])["total"],
        0
    );
    assert!(!lab
        .run("demo", &["inventory", "add", path])
        .status
        .success());
    assert_eq!(lab.check("local", &["roots"], 3), serde_json::json!([]));
    assert_eq!(
        lab.check("local", &["search", "照片"], 3),
        serde_json::json!([])
    );
    let sources = lab.ok("local", &["inventory", "sources"]);
    let id = sources[0]["id"].to_string();
    lab.check("local", &["inventory", "forget", &id], 6);
    assert_eq!(lab.ok("local", &["inventory", "stats"])["files"], 2);
    let vault = lab.ok("local", &["backup"]);
    lab.ok("copy", &["restore", vault["backup"].as_str().unwrap()]);
    assert_eq!(lab.ok("copy", &["inventory", "stats"])["files"], 2);
    assert_eq!(
        fs::read_to_string(shelf.join("照片001.txt")).unwrap(),
        "NOT_INDEXED_CONTENT"
    );
}

#[test]
fn tools_are_isolated_in_demo() {
    let lab = Lab::new();
    let data = lab.ok("demo", &["monitor"]);
    assert!(data["demo"] == true && data["rows"].as_array().unwrap().len() == 2);
    assert_eq!(data, lab.ok("demo", &["monitor"]));
    assert_eq!(lab.ok("demo", &["devices"])["logical_cpus"], 4);
    assert_eq!(lab.ok("demo", &["git"])["rows"][0]["branch"], "main");
    let trials = lab.ok("demo", &["revisit", "示波器"]);
    assert!(trials["rows"][0]["detail"].to_string().contains("青岚"));
    let annual = lab.ok("demo", &["yearbook", "2025"]);
    assert!(annual["rows"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["year"] == 2025));
    assert!(!annual["rows"].as_array().unwrap().is_empty());
    let profiles = lab.ok("demo", &["prometheus", "星桥 传感 year:2027"]);
    assert!(!profiles["rows"].as_array().unwrap().is_empty());
    let report = lab.ok("demo", &["doctor"]);
    assert_eq!(report["schema"], 12);
    assert_eq!(report["cloud"], false);
    for args in [
        vec!["prometheus", "--source", "not-a-snapshot"],
        vec!["prometheus", "--forget"],
        vec!["ocr", "p"],
        vec!["access", "p", "request"],
        vec!["model", "p", "test", "--name", "fixture", "--send"],
    ] {
        assert!(!lab.run("demo", &args).status.success());
    }
    assert!(!lab.root().join("personal").exists());
}

#[test]
fn upgrade_backup_remains_compatible_and_grants_do_not_restore() {
    use rusqlite::Connection;
    let lab = Lab::new();
    let dir = lab.root().join("stage");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("olympus.sqlite");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(include_str!("../migrations/001_core.sql"))
        .unwrap();
    db.execute_batch(include_str!("../migrations/002_files.sql"))
        .unwrap();
    db.execute_batch("PRAGMA application_id=0x4f4c5950;PRAGMA user_version=2;
        CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY,applied_at TEXT DEFAULT CURRENT_TIMESTAMP);
        INSERT INTO schema_migrations(version) VALUES(1),(2);
        INSERT INTO settings VALUES('mode','local');
        INSERT INTO records(id,kind,title) VALUES('e','experiment','蓝桥');").unwrap();
    drop(db);
    assert!(!lab.run("stage", &["doctor"]).status.success());
    let status = lab.ok("stage", &["upgrade"]);
    assert_eq!(status["plan"]["from"], 2);
    assert_eq!(status["upgraded"], false);
    assert!(!dir.join("backups").exists());
    assert_eq!(lab.ok("stage", &["upgrade", "--apply"])["upgraded"], true);
    assert_eq!(lab.ok("stage", &["doctor"])["integrity"], "ok");
    lab.ok("stage", &["doctor"]);
    let copies: Vec<_> = fs::read_dir(dir.join("backups"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(copies.len(), 1);
    let snapshot = copies[0].path();
    assert_eq!(
        Connection::open(&snapshot)
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        2
    );
    let db = Connection::open(&path).unwrap();
    db.execute_batch("UPDATE records SET privacy='request';INSERT INTO settings VALUES('prometheus','example.sqlite');
        INSERT INTO handoffs(token,kind,target,digest,expires) VALUES('grant','record','e','example',unixepoch()+900);").unwrap();
    drop(db);
    let backup = lab.ok("stage", &["backup"]);
    lab.ok("beta", &["restore", backup["backup"].as_str().unwrap()]);
    assert_eq!(lab.ok("beta", &["doctor"])["prometheus"], false);
    assert_eq!(
        lab.ok("beta", &["harness", "list"])["items"],
        serde_json::json!([])
    );
    assert_eq!(lab.ok("beta", &["show", "e"])["privacy"], "local");
    assert_eq!(lab.ok("stage", &["show", "e"])["privacy"], "request");
    lab.ok("before", &["restore", snapshot.to_str().unwrap()]);
    assert_eq!(lab.ok("before", &["show", "e"])["title"], "蓝桥");
}

#[test]
fn stdio_exposes_only_the_approved_queue() {
    use std::io::Write;
    let lab = Lab::new();
    lab.ok("scratch", &["init"]);
    lab.ok(
        "scratch",
        &["create", r#"{"kind":"idea","title":"内部标记"}"#],
    );
    assert!(!lab.run("demo", &["mcp"]).status.success());
    let mut server = Command::new(
        std::env::var_os("OLYMPUS_TEST_EXE")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_olympus").into()),
    )
    .current_dir(lab.0.path())
    .env("OLYMPUS_HOME", lab.root())
    .args(["--workspace", "scratch", "mcp"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    let mut input = server.stdin.take().unwrap();
    for msg in [
        r#"{"jsonrpc":"2.0","id":0,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"olympus_collect","arguments":{}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"olympus_propose","arguments":{"ticket":"unknown","action":"tag","value":"x"}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"apply","arguments":{}}}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"olympus_collect","arguments":{"path":"private"}}}"#,
        r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#,
        "not json",
    ] {
        writeln!(input, "{msg}").unwrap();
    }
    drop(input);
    let run = server.wait_with_output().unwrap();
    assert!(run.status.success());
    let output = String::from_utf8(run.stdout).unwrap();
    assert!(!output.contains("内部标记"));
    assert!(run.stderr.is_empty());
    let replies: Vec<Value> = output
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(replies.len(), 9);
    assert_eq!(replies[0]["error"]["code"], -32002);
    assert_eq!(replies[1]["id"], "a");
    assert_eq!(replies[1]["result"]["protocolVersion"], "2025-11-25");
    let tools = replies[2]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0]["name"], "olympus_collect");
    assert_eq!(tools[1]["name"], "olympus_propose");
    assert_eq!(
        replies[3]["result"]["content"][0]["text"],
        r#"{"materials":[]}"#
    );
    assert_eq!(replies[4]["result"]["isError"], true);
    assert_eq!(replies[5]["error"]["code"], -32602);
    assert_eq!(replies[6]["result"]["isError"], true);
    assert_eq!(replies[7]["result"], serde_json::json!({}));
    assert_eq!(replies[8]["error"]["code"], -32700);
    assert!(!lab.root().join("personal").exists());
}

#[test]
fn non_interactive_about_is_stateless() {
    let lab = Lab::new();
    let about = lab.ok("personal", &["about", "--fun"]);
    assert!(about["en"]
        .as_str()
        .unwrap()
        .starts_with("Programmer Avoids"));
    assert!(!lab.root().exists());
}

#[test]
fn national_rank_needs_positive_evidence_and_offline_roots_are_reported() {
    let lab = Lab::new();
    lab.ok("scratch", &["init"]);
    let award = lab.ok(
        "scratch",
        &["create", r#"{"title":"校内奖","kind":"award"}"#],
    );
    let proof=serde_json::json!({"record_id":award["id"],"field":"level","value":"非国家级","review_state":"verified"}).to_string();
    lab.ok("scratch", &["evidence", &proof]);
    let report = lab.ok("scratch", &["ask", "我有哪些国奖"]);
    assert_eq!(report["verified"], serde_json::json!([]));
    assert_eq!(report["pending"], serde_json::json!([]));
    let root = lab.0.path().join("synthetic");
    fs::create_dir(&root).unwrap();
    lab.ok("scratch", &["add-root", "synthetic"]);
    fs::rename(&root, lab.0.path().join("disconnected")).unwrap();
    lab.check("scratch", &["scan"], 4);
    assert_eq!(
        lab.ok("scratch", &["ask", "我有哪些国奖"])["scope"]["unscanned"][0]["state"],
        "offline"
    );
}
