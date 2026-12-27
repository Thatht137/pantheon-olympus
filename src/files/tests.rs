use super::*;
use tempfile::TempDir;

fn fixture() -> Result<(TempDir, Connection, PathBuf)> {
    let temp = tempfile::tempdir()?;
    let root = normalized(temp.path())?.join("星桥资料");
    fs::create_dir(&root)?;
    let db = Connection::open_in_memory()?;
    crate::db::migrate(&db)?;
    add_root(&db, &root, None)?;
    Ok((temp, db, root))
}

#[test]
fn project_directory_is_located_without_scan_or_move_rights() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = normalized(temp.path())?.join("合成目录");
    fs::create_dir(&dir)?;
    let db = Connection::open_in_memory()?;
    crate::db::migrate(&db)?;
    db.execute(
        "INSERT INTO records(id,kind,title) VALUES('x','project','合成项目')",
        [],
    )?;
    db.execute("INSERT INTO project_paths VALUES('x',?,0)", [text(&dir)?])?;
    assert_eq!(find_path(&db, "x", false, None)?.0, dir);
    assert!(find_path(&db, "x", false, Some("not-a-project")).is_err());
    assert!(find_path(&db, "x", true, None).is_err());
    assert_eq!(count(&db, "SELECT count(*) FROM roots")?, 0);
    assert_eq!(count(&db, "SELECT count(*) FROM inventory_sources")?, 0);
    Ok(())
}

fn refresh(db: &Connection) -> Result<Value> {
    scan(db, &AtomicBool::new(false), |_| {})
}

fn count(db: &Connection, statement: &str) -> Result<i64> {
    Ok(db.query_row(statement, [], |r| r.get(0))?)
}

fn field(db: &Connection, statement: &str) -> Result<String> {
    Ok(db.query_row(statement, [], |r| r.get(0))?)
}

#[test]
fn scope_and_incremental_scan() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    for dir in [".git", ".ssh", "target", "node_modules", "build"] {
        fs::create_dir(root.join(dir))?;
        fs::write(root.join(dir).join("不索引.txt"), "内部")?;
    }
    for file in [
        ".env",
        "api_key.txt",
        "credentials.json",
        "private.pem",
        "olympus.sqlite",
        "sample.db-wal",
        "id_rsa",
    ] {
        fs::write(root.join(file), "内部")?;
    }
    fs::write(root.join("误放.txt"), "password=合成示例")?;
    fs::create_dir(root.join("子目录"))?;
    fs::write(root.join("记录.txt"), "示波器")?;
    fs::write(root.join("同内容.txt"), "示波器")?;
    fs::write(root.join("子目录/记录.txt"), "频谱仪")?;
    fs::write(root.join("001.png"), [0, 1, 2, 3])?;
    assert_eq!(preview_root(&db, &root)?["files"], 5);
    assert_eq!(count(&db, "SELECT count(*) FROM files")?, 0);
    let first = refresh(&db)?;
    assert_eq!(first["indexed"], 4);
    assert_eq!(count(&db, "SELECT count(*) FROM files")?, 3);
    assert_eq!(count(&db, "SELECT count(*) FROM locations")?, 4);
    assert_eq!(
        count(&db, "SELECT count(*) FROM records WHERE kind='file'")?,
        3
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM files WHERE body LIKE '%内部%' OR body LIKE '%合成示例%'"
        )?,
        0
    );
    assert_eq!(
        field(
            &db,
            "SELECT extraction_state FROM files WHERE media_type='image/png'"
        )?,
        "unindexed"
    );
    assert_eq!(refresh(&db)?["unchanged"], 4);
    assert_eq!(count(&db, "SELECT count(*) FROM record_files")?, 3);
    Ok(())
}

#[test]
fn cancellation_retry_and_offline_root() -> Result<()> {
    let (temp, db, root) = fixture()?;
    for index in 0..150 {
        fs::write(root.join(format!("记录{index}.txt")), index.to_string())?;
    }
    let cancelled = AtomicBool::new(false);
    let first = scan(&db, &cancelled, |n| {
        if n == 129 {
            cancelled.store(true, Ordering::Relaxed);
        }
    })?;
    assert_eq!(first["processed"], 129);
    assert_eq!(first["cancelled"], true);
    assert_eq!(refresh(&db)?["unchanged"], 129);
    assert_eq!(count(&db, "SELECT count(*) FROM files")?, 150);
    let offline = temp.path().join("离线");
    fs::rename(&root, &offline)?;
    assert_eq!(refresh(&db)?["offline"], 1);
    assert_eq!(
        count(&db, "SELECT count(*) FROM locations WHERE state='offline'")?,
        150
    );
    fs::rename(offline, &root)?;
    assert_eq!(refresh(&db)?["unchanged"], 150);
    Ok(())
}

#[test]
fn evidence_is_retained_when_original_changes() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    let source = root.join("证明.txt");
    fs::write(&source, "原始证明")?;
    refresh(&db)?;
    db.execute(
        "INSERT INTO records(id,kind,title) VALUES('award','award','星桥奖')",
        [],
    )?;
    db.execute(
        "INSERT INTO evidence(id,record_id,field,value,file_id,review_state)
        SELECT 'proof','award','year','2025',id,'verified' FROM files",
        [],
    )?;
    fs::write(source, "变更后的证明")?;
    refresh(&db)?;
    assert_eq!(field(&db, "SELECT review_state FROM evidence")?, "stale");
    assert_eq!(
        field(
            &db,
            "SELECT body FROM files f JOIN evidence e ON f.id=e.file_id"
        )?,
        "原始证明"
    );
    assert_eq!(
        count(&db, "SELECT count(*) FROM locations WHERE state='changed'")?,
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM locations WHERE state='available'"
        )?,
        1
    );
    Ok(())
}

#[test]
fn preview_does_not_mutate_and_move_is_reversible() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    let source = root.join("001.txt");
    let target = root.join("证书.txt");
    fs::write(&source, "原件")?;
    refresh(&db)?;
    let id = field(&db, "SELECT id FROM files")?;
    let plan = preview_move(&db, &source, &target)?;
    assert_eq!(fs::read_to_string(&source)?, "原件");
    assert!(!target.exists());
    assert_eq!(count(&db, "SELECT count(*) FROM operations")?, 0);
    let moved = execute(&db, &plan)?;
    assert_eq!(fs::read_to_string(&target)?, "原件");
    assert!(!source.exists());
    assert_eq!(field(&db, "SELECT path FROM locations")?, text(&target)?);
    assert_eq!(field(&db, "SELECT id FROM files")?, id);
    let move_id = moved["id"].as_str().unwrap();
    let undo = preview_undo(&db, move_id)?;
    execute(&db, &undo)?;
    assert!(preview_undo(&db, move_id).is_err());
    assert_eq!(fs::read_to_string(&source)?, "原件");
    assert!(!target.exists());
    assert_eq!(field(&db, "SELECT path FROM locations")?, text(&source)?);
    Ok(())
}

#[test]
fn conflicts_edits_and_scope_are_rechecked() -> Result<()> {
    let (temp, db, root) = fixture()?;
    let source = root.join("01.txt");
    let target = root.join("02.txt");
    fs::write(&source, "原件")?;
    refresh(&db)?;
    assert!(preview_move(&db, &source, &temp.path().join("外部.txt")).is_err());
    assert!(preview_move(&db, &source, &root.join("../越界.txt")).is_err());
    assert!(preview_move(&db, &source, &root.join(".env")).is_err());
    let plan = preview_move(&db, &source, &target)?;
    fs::write(&target, "目标")?;
    assert!(execute(&db, &plan).is_err());
    assert_eq!(preview_move(&db, &source, &target)?["conflict"], true);
    assert_eq!(fs::read_to_string(target)?, "目标");
    let second = preview_move(&db, &source, &root.join("03.txt"))?;
    fs::write(&source, "修改")?;
    assert!(execute(&db, &second).is_err());
    assert_eq!(fs::read_to_string(source)?, "修改");
    Ok(())
}

#[test]
fn undo_never_replaces_or_moves_a_substitute() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    let source = root.join("01.txt");
    let target = root.join("02.txt");
    fs::write(&source, "原件")?;
    refresh(&db)?;
    let moved = execute(&db, &preview_move(&db, &source, &target)?)?;
    let id = moved["id"].as_str().unwrap();
    fs::write(&source, "新占用")?;
    assert!(execute(&db, &preview_undo(&db, id)?).is_err());
    assert_eq!(fs::read_to_string(&source)?, "新占用");
    fs::rename(&source, root.join("占用.txt"))?;
    let undo = preview_undo(&db, id)?;
    fs::rename(&target, root.join("副本.txt"))?;
    fs::write(&target, "原件")?;
    assert!(execute(&db, &undo).is_err());
    refresh(&db)?;
    assert!(preview_undo(&db, id).is_err());
    assert!(target.exists() && !source.exists());
    Ok(())
}

#[test]
fn recovery_only_updates_the_index() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    let source = root.join("原件.txt");
    let target = root.join("目标.txt");
    fs::write(&source, "原件")?;
    refresh(&db)?;
    let plan = preview_move(&db, &source, &target)?;
    let interrupted = |id: &str| {
        db.execute(
            "INSERT INTO operations(id,kind,state,payload) VALUES(?1,'move','pending',?2)",
            params![id, plan.to_string()],
        )
    };
    interrupted("before")?;
    assert_eq!(recover(&db)?["recovered"], 1);
    assert!(source.exists() && !target.exists());
    interrupted("after")?;
    fs::rename(&source, &target)?;
    assert_eq!(recover(&db)?["recovered"], 1);
    assert_eq!(field(&db, "SELECT path FROM locations")?, text(&target)?);
    assert!(target.exists() && !source.exists());
    assert_eq!(recover(&db)?["recovered"], 0);
    Ok(())
}

#[test]
fn remove_index_preserves_originals_and_other_roots() -> Result<()> {
    let (temp, db, root) = fixture()?;
    let other = temp.path().join("另一项目");
    fs::create_dir(&other)?;
    let first = add_root(&db, &root, None)?;
    add_root(&db, &other, None)?;
    fs::write(root.join("独有.txt"), "删除索引")?;
    fs::write(root.join("相同.txt"), "共享")?;
    fs::write(other.join("相同.txt"), "共享")?;
    refresh(&db)?;
    let report = remove_root(&db, first["id"].as_str().unwrap())?;
    assert_eq!(report["removed"], 1);
    assert_eq!(
        count(&db, "SELECT count(*) FROM records WHERE kind='file'")?,
        1
    );
    assert_eq!(field(&db, "SELECT body FROM files")?, "共享");
    assert_eq!(fs::read_to_string(root.join("独有.txt"))?, "删除索引");
    assert_eq!(fs::read_to_string(root.join("相同.txt"))?, "共享");
    Ok(())
}

#[test]
fn workspace_and_untrusted_formats() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("workspaces/sandbox");
    fs::create_dir_all(&home)?;
    let db = Connection::open(home.join("olympus.sqlite"))?;
    crate::db::migrate(&db)?;
    add_root(&db, temp.path(), None)?;
    assert!(add_root(&db, &home, None).is_err());
    fs::write(home.join("私有.txt"), "合成私库")?;
    fs::write(temp.path().join("程序.ps1"), "echo blocked")?;
    fs::write(temp.path().join("001.bmp"), [0, 1, 2])?;
    assert_eq!(refresh(&db)?["indexed"], 2);
    let script = field(&db, "SELECT id FROM records WHERE title='程序.ps1'")?;
    let photo = field(&db, "SELECT id FROM records WHERE title='001.bmp'")?;
    assert!(!find_path(&db, &script, true, None)?.1["original"]
        .as_bool()
        .unwrap());
    assert_eq!(
        find_path(&db, &photo, false, None)?.0,
        normalized(temp.path())?
    );
    assert!(find_path(&db, &photo, true, None)?.0.is_file());
    assert!(find_path(&db, &photo, true, Some("other.bmp")).is_err());
    fs::write(temp.path().join("001.bmp"), [3, 4, 5])?;
    assert!(find_path(&db, &photo, true, None).is_err());
    Ok(())
}

#[test]
fn nested_paths_and_links() -> Result<()> {
    let (temp, db, root) = fixture()?;
    let dir = (0..16).fold(root.clone(), |path, _| path.join("long_path_中文文件夹"));
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("测试.txt"), "长路径")?;
    let outside = temp.path().join("其他项目");
    fs::create_dir(&outside)?;
    fs::write(outside.join("不可见.txt"), "外部")?;
    let link = root.join("越界");
    #[cfg(target_os = "linux")]
    std::os::unix::fs::symlink(&outside, &link)?;
    #[cfg(windows)]
    if let Err(err) = std::os::windows::fs::symlink_dir(&outside, &link) {
        if err.raw_os_error() != Some(1314) {
            return Err(err.into());
        }
    }
    assert_eq!(refresh(&db)?["indexed"], 1);
    if link.exists() {
        assert!(preview_root(&db, &link).is_err());
        assert!(preview_move(&db, &dir.join("测试.txt"), &link.join("目标.txt")).is_err());
    }
    Ok(())
}

#[test]
fn projects_own_separate_subtrees() -> Result<()> {
    for child_first in [true, false] {
        let db = Connection::open_in_memory()?;
        crate::db::migrate(&db)?;
        db.execute("INSERT INTO settings VALUES('mode','local')", [])?;
        let tmp = tempfile::tempdir()?;
        let parent = tmp.path().join("parent");
        let sub = parent.join("复测");
        fs::create_dir_all(&sub)?;
        let p = parent.join("a.txt");
        let c = sub.join("b.txt");
        fs::write(&p, "parent")?;
        fs::write(&c, "child")?;
        let (one, two) = if child_first {
            (&sub, &parent)
        } else {
            (&parent, &sub)
        };
        let a = crate::register(&db, one)?;
        refresh(&db)?;
        let plan = preview_root(&db, two)?;
        assert_eq!(plan["projects"][0]["title"], a["title"]);
        let b = crate::register(&db, two)?;
        assert_eq!(refresh(&db)?["processed"], 2);
        assert_eq!(refresh(&db)?["unchanged"], 2);
        for item in [&a, &b] {
            let docs = crate::workspace::docs(&db, item["id"].as_str().unwrap(), "")?;
            assert_eq!(docs.len(), 1);
            assert!(
                Path::new(docs[0]["path"].as_str().unwrap()).parent()
                    == Some(Path::new(item["path"].as_str().unwrap()))
            );
        }
        let child = if child_first { a } else { b };
        remove_root(&db, child["root_id"].as_str().unwrap())?;
        assert_eq!(refresh(&db)?["processed"], 1);
        assert!(preview_move(&db, &p, &sub.join("test.txt")).is_err());
        assert_eq!(fs::read(&c)?, b"child");
    }
    Ok(())
}

#[test]
fn clearing_text_keeps_originals_and_revokes_related_grants() -> Result<()> {
    let (_dir, db, root) = fixture()?;
    let src = root.join("观测.txt");
    let body = "复查合成观测台";
    fs::write(&src, body)?;
    fs::write(root.join("另一位置.txt"), body)?;
    let cancel = AtomicBool::new(false);
    scan(&db, &cancel, |_| {})?;
    let id = field(&db, "SELECT id FROM files")?;
    let before = extract::indexed(&db, &id, None)?;
    db.execute("INSERT INTO handoffs(token,kind,target,digest,expires) VALUES('tx','text',?,'example',unixepoch()+900)",[&id])?;
    assert!(extract::clear(&db, &before).is_err());
    let plan = extract::indexed(&db, &id, None)?;
    assert_eq!(plan["handoffs"], 1);
    assert_eq!(extract::clear(&db, &plan)?["indexed"], false);
    assert_eq!(count(&db, "SELECT count(*) FROM locations")?, 2);
    assert_eq!(count(&db, "SELECT count(*) FROM handoffs")?, 0);
    assert_eq!(field(&db, "SELECT body FROM files")?, "");
    let root_id = field(&db, "SELECT id FROM roots")?;
    db.execute("INSERT INTO review_sources(root_id) VALUES(?)", [&root_id])?;
    scanner::scan_observed(&db, &cancel, |_| {}, Some(&root_id))?;
    assert_eq!(field(&db, "SELECT body FROM files")?, "");
    scan(&db, &cancel, |_| {})?;
    assert_eq!(extract::indexed(&db, &id, None)?["body"], body);
    assert_eq!(fs::read_to_string(src)?, body);
    assert_eq!(fs::read_to_string(root.join("另一位置.txt"))?, body);
    Ok(())
}
