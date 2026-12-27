use super::*;

fn fixture() -> Result<(tempfile::TempDir, Connection, PathBuf)> {
    let temp = tempfile::tempdir()?;
    let root = normalized(temp.path())?.join("个人素材");
    fs::create_dir(&root)?;
    let db = Connection::open_in_memory()?;
    crate::db::migrate(&db)?;
    Ok((temp, db, root))
}

fn refresh(db: &Connection, path: &Path) -> Result<Value> {
    index(db, path, &AtomicBool::new(false))
}

#[test]
fn references_survive_refresh_but_never_follow_a_replacement() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    let path = root.join("星河笔记.md");
    fs::write(&path, "synthetic")?;
    fs::write(root.join("未收录.md"), "fixture")?;
    refresh(&db, &root)?;
    let source: i64 = db.query_row("SELECT id FROM inventory_sources", [], |r| r.get(0))?;
    db.execute_batch(
        "INSERT INTO records(id,kind,title) VALUES('s','note','手记'),('t','note','抄本');",
    )?;
    let id = list(&db, "星河", 0, 2)?["rows"][0]["id"].as_i64().unwrap();
    link(&db, "s", id)?;
    link(&db, "t", id)?;
    assert_eq!(collection(&db, "", "", 0, 2)?["total"], 1);
    assert_eq!(collection(&db, "s", "未收录", 0, 2)?["total"], 0);
    let reference = collection(&db, "s", "个人素材/星河", 0, 2)?["rows"][0]["reference"]
        .as_i64()
        .unwrap();
    assert_eq!(locate(&db, linked_item(&db, reference)?)?, root);
    assert_eq!(
        crate::catalog::search(&db, "星河")?
            .as_array()
            .unwrap()
            .len(),
        2
    );
    refresh(&db, &root)?;
    let next = linked_item(&db, reference)?;
    assert_eq!(id, next);
    assert_eq!(locate(&db, next)?, root);
    fs::write(&path, "updated material")?;
    assert!(locate(&db, next).is_err());
    refresh(&db, &root)?;
    assert!(linked_item(&db, reference).is_err());
    forget(&db, source)?;
    assert_eq!(collection(&db, "", "", 0, 2)?["total"], 0);
    assert!(path.exists());
    Ok(())
}

#[test]
fn only_metadata_is_indexed_and_located() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    let sub = root.join("年鉴");
    fs::create_dir(&sub)?;
    let name = "Raw_%片段.txt";
    let path = sub.join(name);
    fs::write(&path, "SYNTHETIC_BODY")?;
    fs::write(root.join("同内容.txt"), "SYNTHETIC_BODY")?;
    let stats = refresh(&db, &root)?;
    assert_eq!(stats["files"], 2);
    assert_eq!(stats["bytes"], 28);
    assert_eq!(stats.as_object().unwrap().len(), 5);
    assert_eq!(count(&db)?, 2);
    assert_eq!(list(&db, "SYNTHETIC_BODY", 0, 5)?["total"], 0);
    assert_eq!(list(&db, "' OR 1=1 --", 0, 5)?["total"], 0);
    assert_eq!(list(&db, "年鉴/raw", 0, 5)?["total"], 1);
    let page = list(&db, "年鉴 RAW_%", 0, 5)?;
    let first = &page["rows"][0];
    assert_eq!(first["title"], name);
    assert_eq!(first["path"], text(&path)?);
    assert_eq!(first["size"], 14);
    assert_eq!(first["modified"].as_str().unwrap().len(), 19);
    let id = first["id"].as_i64().unwrap();
    assert_eq!(locate(&db, id)?, sub);
    let empty: i64 = db.query_row(
        "SELECT (SELECT count(*) FROM roots)+(SELECT count(*) FROM files)
        +(SELECT count(*) FROM locations)+(SELECT count(*) FROM records)
        +(SELECT count(*) FROM project_paths)+(SELECT count(*) FROM operations)",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(empty, 0);
    fs::write(&path, "edited")?;
    assert!(locate(&db, id).is_err());
    refresh(&db, &root)?;
    assert_eq!(count(&db)?, 2);
    assert!(locate(&db, id).is_err());
    Ok(())
}

#[test]
fn ignores_marked_and_private_folders_without_dropping_common_names() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    for dir in [
        ".git",
        ".ssh",
        "私人密钥",
        "密码记录",
        ".codex",
        ".claude",
        ".olympus-build",
        ".prometheus-build",
        "__pycache__",
        "node_modules",
        "marked",
        "crate/target",
        "crate/build",
        "crate/dist",
        "dist",
        "target",
        "build",
        "Windows",
        "AppData",
    ] {
        fs::create_dir_all(root.join(dir))?;
        fs::write(root.join(dir).join("fixture.txt"), "fixture")?;
    }
    fs::write(root.join("marked").join(MARKER), [255, 0, 255])?;
    fs::write(root.join("crate/Cargo.toml"), "fixture")?;
    for name in [
        "key.pem",
        ".env",
        "credentials.json",
        "my-password.txt",
        "密码清单.txt",
        "private.sqlite",
        "id_rsa",
    ] {
        fs::write(root.join(name), "fixture")?;
    }
    let report = refresh(&db, &root)?;
    assert_eq!(report["errors"], 0);
    assert_eq!(list(&db, "fixture.txt", 0, 20)?["total"], 5);
    for q in ["fixture.txt", "windows/fixture.txt", "missing-file"] {
        assert_eq!(
            json!(first_matches(&db, q, 2)?),
            list(&db, q, 0, 2)?["rows"]
        );
    }
    assert_eq!(list(&db, "marked", 0, 20)?["total"], 0);
    assert_eq!(list(&db, "crate/target", 0, 20)?["total"], 0);
    assert_eq!(count(&db)?, 6);
    assert!(refresh(&db, &root.join(".ssh/id_rsa")).is_err());
    let row = list(&db, "windows/fixture.txt", 0, 1)?;
    let id = row["rows"][0]["id"].as_i64().unwrap();
    fs::write(root.join("Windows").join(MARKER), "")?;
    assert!(locate(&db, id).is_err());
    refresh(&db, &root)?;
    assert_eq!(count(&db)?, 5);
    Ok(())
}

#[test]
fn individual_files_do_not_authorize_their_siblings() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    let one = root.join("001.bmp");
    let two = root.join("002.bmp");
    fs::write(&one, "1")?;
    fs::write(&two, "2")?;
    let volume = root.ancestors().last().unwrap();
    assert!(refresh(&db, volume).is_err());
    refresh(&db, &one)?;
    assert_eq!(count(&db)?, 1);
    assert_eq!(list(&db, "002", 0, 1)?["total"], 0);
    let page = list(&db, "", 0, 1)?;
    assert_eq!(locate(&db, page["rows"][0]["id"].as_i64().unwrap())?, root);
    assert!(refresh(&db, &root).is_err());
    refresh(&db, &two)?;
    let origins = sources(&db)?;
    assert_eq!(origins.as_array().unwrap().len(), 2);
    assert_eq!(origins[0]["kind"], "file");
    forget(&db, origins[0]["id"].as_i64().unwrap())?;
    assert_eq!(count(&db)?, 1);
    assert_eq!(list(&db, "002", 0, 1)?["total"], 1);
    assert_eq!(fs::read_to_string(one)?, "1");
    assert_eq!(fs::read_to_string(two)?, "2");
    Ok(())
}

#[test]
fn cancellation_and_failure_keep_the_previous_snapshot() -> Result<()> {
    let (temp, db, root) = fixture()?;
    fs::write(root.join("before.txt"), "x")?;
    refresh(&db, &root)?;
    let previous = list(&db, "", 0, 10)?;
    fs::write(root.join("new.txt"), "y")?;
    assert_eq!(
        index(&db, &root, &AtomicBool::new(true))?["cancelled"],
        true
    );
    assert_eq!(list(&db, "", 0, 10)?, previous);
    db.execute_batch(
        "CREATE TRIGGER cancel_write BEFORE INSERT ON inventory_items
        WHEN NEW.title='new.txt' BEGIN SELECT RAISE(ABORT,'测试中断'); END;",
    )?;
    assert!(refresh(&db, &root).is_err());
    assert_eq!(list(&db, "", 0, 10)?, previous);
    fs::rename(&root, temp.path().join("离线"))?;
    assert!(refresh(&db, &root).is_err());
    assert_eq!(list(&db, "", 0, 10)?, previous);
    Ok(())
}

#[test]
fn large_page_offsets_and_bounds() -> Result<()> {
    let (_temp, db, _root) = fixture()?;
    db.execute_batch(
        "INSERT INTO inventory_sources(id,path,files) VALUES(1,'fixture',2048);
        INSERT INTO inventory_directories(id,source_id,path) VALUES(1,1,'fixture');
        WITH RECURSIVE numbers(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM numbers WHERE n<2048)
        INSERT INTO inventory_items(directory_id,title,size,modified_ns)
        SELECT 1,printf('entry-%04d',n),n,0 FROM numbers;",
    )?;
    let last = list(&db, "", 2046, 40)?;
    assert_eq!(last["offset"], 2046);
    assert_eq!(last["total"], 2048);
    assert_eq!(last["rows"].as_array().unwrap().len(), 2);
    assert_eq!(last["rows"][0]["title"], "entry-2047");
    let filtered = list(&db, "ENTRY-20", 47, 10)?;
    assert_eq!(filtered["total"], 49);
    assert_eq!(filtered["rows"][0]["title"], "entry-2047");
    assert_eq!(list(&db, "", 9000, 10)?["rows"], json!([]));
    assert_eq!(list(&db, "", 0, 0)?["rows"], json!([]));
    Ok(())
}

#[test]
fn private_area_and_demo_are_never_sources() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("合成盘");
    let home = root.join("workspaces/sandbox");
    fs::create_dir_all(&home)?;
    let db = Connection::open(home.join("olympus.sqlite"))?;
    crate::db::migrate(&db)?;
    fs::write(home.join("marker.txt"), "private")?;
    fs::write(root.join("public.txt"), "public")?;
    assert!(refresh(&db, &home).is_err());
    assert_eq!(refresh(&db, &root)?["files"], 1);
    let page = list(&db, "", 0, 1)?;
    assert_eq!(page["rows"][0]["title"], "public.txt");
    let id = page["rows"][0]["id"].as_i64().unwrap();
    db.execute("INSERT INTO settings VALUES('mode','demo')", [])?;
    assert!(count(&db).is_err());
    assert!(list(&db, "", 0, 1).is_err());
    assert!(sources(&db).is_err());
    assert!(locate(&db, id).is_err());
    assert!(forget(&db, 1).is_err());
    assert!(refresh(&db, &root).is_err());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn symlinks_are_skipped_without_opening_regular_files() -> Result<()> {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let (temp, db, root) = fixture()?;
    let file = root.join("read-denied.txt");
    fs::write(&file, "body")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000))?;
    symlink(temp.path(), root.join("link"))?;
    symlink(&file, root.join("redirect"))?;
    let report = refresh(&db, &root)?;
    assert_eq!(report["files"], 1);
    assert_eq!(report["excluded"], 2);
    assert!(refresh(&db, &root.join("redirect")).is_err());
    Ok(())
}

#[cfg(windows)]
#[test]
fn windows_hidden_files_are_skipped() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN;
    let (_temp, db, root) = fixture()?;
    File::options()
        .create_new(true)
        .write(true)
        .attributes(FILE_ATTRIBUTE_HIDDEN)
        .open(root.join("hidden.txt"))?;
    assert_eq!(refresh(&db, &root)?["excluded"], 1);
    assert_eq!(count(&db)?, 0);
    Ok(())
}

#[test]
fn refreshing_preserves_identity_and_lists_real_changes() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    let a = root.join("001 照片.bmp");
    let b = root.join("旧的手稿.md");
    fs::write(&a, b"one")?;
    fs::write(&b, b"two")?;
    refresh(&db, &root)?;
    let before = recent(&db, "", 0, 10)?;
    assert_eq!(before["total"], 2);
    assert_eq!(before["rows"][0]["change"], "baseline");
    refresh(&db, &root)?;
    assert_eq!(before["rows"], recent(&db, "", 0, 10)?["rows"]);
    let first = list(&db, "001", 0, 1)?["rows"][0]["id"].as_i64().unwrap();
    assert_eq!(located_file(&db, first)?, a);
    db.execute(
        "INSERT INTO records(id,kind,title) VALUES('n','note','手册')",
        [],
    )?;
    link(&db, "n", first)?;
    fs::write(&a, b"image was changed")?;
    fs::rename(&b, root.join("新手稿.md"))?;
    refresh(&db, &root)?;
    assert_eq!(recent(&db, "手稿", 0, 2)?["rows"][0]["change"], "added");
    assert_eq!(recent(&db, "旧的", 0, 2)?["total"], 0);
    assert_eq!(
        recent(&db, "个人素材/001", 0, 1)?["rows"][0]["change"],
        "modified"
    );
    assert!(linked_item(&db, 1).is_err());
    let current = current_item(&db, 1)?;
    assert_ne!(current, first);
    assert_eq!(located_file(&db, current)?, a);
    assert_eq!(recent(&db, "", 1, 1)?["rows"].as_array().unwrap().len(), 1);
    assert_eq!(count(&db)?, 2);
    Ok(())
}

#[test]
fn discovering_projects_never_expands_a_single_file_or_restores_a_forgotten_source() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    let a = root.join("飞梭");
    let b = root.join("明月");
    let skip = root.join("私用");
    for p in [&a, &b, &skip] {
        fs::create_dir_all(p)?;
    }
    fs::write(skip.join(MARKER), "")?;
    fs::write(a.join("一个.txt"), "one")?;
    fs::write(a.join("另一个.txt"), "two")?;
    refresh(&db, &a.join("一个.txt"))?;
    assert!(!watch::enabled(&db)?);
    assert_eq!(watch::projects(&db, &root)?, 2);
    assert_eq!(watch::discover(&db)?, 0);
    assert_eq!(sources(&db)?.as_array().unwrap().len(), 2);
    assert_eq!(count(&db)?, 1);
    let id = revision(&db, &b)?.unwrap().0;
    forget(&db, id)?;
    fs::create_dir(root.join("新计划"))?;
    assert_eq!(watch::discover(&db)?, 1);
    assert_eq!(sources(&db)?.as_array().unwrap().len(), 2);
    assert!(revision(&db, &b)?.is_none());
    assert!(update(&db, &b, Some(id), &AtomicBool::new(false)).is_err());
    assert_eq!(
        db.query_row("SELECT count(*) FROM project_paths", [], |r| r
            .get::<_, i64>(0))?,
        3
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM roots", [], |r| r.get::<_, i64>(0))?,
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))?,
        0
    );
    watch::configure(&db, true)?;
    assert!(watch::enabled(&db)?);
    watch::configure(&db, false)?;
    assert!(!watch::enabled(&db)?);
    Ok(())
}

#[test]
fn suggestions_are_private_versioned_and_require_a_decision() -> Result<()> {
    let (_temp, db, root) = fixture()?;
    fs::write(root.join("001.md"), "fixture")?;
    refresh(&db, &root)?;
    db.execute_batch(
        "INSERT INTO settings VALUES('mode','local');
        INSERT INTO suggestions VALUES('draft:one','study','星河');
        INSERT INTO suggestion_items VALUES('draft:one',1,'星系演化','第一段');",
    )?;
    use crate::catalog::{self, drafts};
    assert!(catalog::search(&db, "星河")?.as_array().unwrap().is_empty());
    assert_eq!(drafts::groups(&db, "演化 type:study")?.len(), 1);
    assert!(drafts::groups(&db, "year:2025")?.is_empty());
    assert_eq!(
        collection(&db, "draft:one", "星系", 0, 1)?["rows"][0]["locator"],
        "第一段"
    );
    assert!(crate::harness::preview(&db, "file", "1").is_err());
    let pending = drafts::review(&db, "draft:one")?;
    db.execute("UPDATE suggestion_items SET subject='银河系'", [])?;
    assert!(drafts::decide(&db, &pending, true).is_err());
    let current = drafts::review(&db, "draft:one")?;
    let rid = drafts::decide(&db, &current, true)?.unwrap();
    assert!(drafts::groups(&db, "")?.is_empty());
    assert_eq!(catalog::get_record(&db, &rid)?["originals"], 1);
    db.execute_batch(
        "INSERT INTO suggestions VALUES('draft:two','study','对照');
        INSERT INTO suggestion_items VALUES('draft:two',1,'对照','第一段');",
    )?;
    let plan = drafts::review(&db, "draft:two")?;
    fs::write(root.join("001.md"), "changed content")?;
    assert!(drafts::decide(&db, &plan, true).is_err());
    refresh(&db, &root)?;
    assert!(drafts::review(&db, "draft:two").is_err());
    assert!(root.join("001.md").is_file());
    Ok(())
}

#[test]
fn project_names_are_separate_from_text_and_stop_at_revoked_children() -> Result<()> {
    for child_first in [true, false] {
        let (_temp, db, folder) = fixture()?;
        db.execute("INSERT INTO settings VALUES('mode','local')", [])?;
        let child = folder.join("模块");
        let blocked = folder.join("私密");
        fs::create_dir(&child)?;
        fs::create_dir(&blocked)?;
        fs::write(folder.join("目录.md"), "只在原件里")?;
        fs::write(child.join("说明.txt"), "内部材料")?;
        fs::write(blocked.join(".olympusignore"), "")?;
        fs::write(blocked.join("不清点.txt"), "不清点")?;
        let register = |p: &Path| crate::register_path(&db, p, None, true);
        let (first, last) = if child_first {
            (&child, &folder)
        } else {
            (&folder, &child)
        };
        let a = register(first)?;
        assert_eq!(a["metadata"], true);
        assert!(watch::enabled(&db)?);
        refresh(&db, first)?;
        let original = list(&db, "说明", 0, 10)?["rows"][0]["id"].as_i64().unwrap();
        let b = register(last)?;
        assert_eq!(b["metadata"], true);
        refresh(&db, &folder)?;
        refresh(&db, &child)?;
        let names = list(&db, "", 0, 10)?;
        assert_eq!(names["total"], 2);
        assert_eq!(list(&db, "说明", 0, 10)?["rows"][0]["id"], original);
        assert!(!db.prepare("SELECT 1 FROM files")?.exists([])?);
        assert!(crate::workspace::find(&db, "只在原件里", false)?.is_empty());
        let scan = crate::files::scan(&db, &AtomicBool::new(false), |_| {})?;
        assert_eq!(scan["processed"], 2);
        assert_eq!(crate::workspace::stats(&db)?[2], 2);
        assert!(crate::workspace::find(&db, "只在原件里", false)?
            .iter()
            .any(|x| x["title"] == "目录.md"));
        let sub = if child_first { a } else { b };
        crate::files::remove_root(&db, sub["root_id"].as_str().unwrap())?;
        refresh(&db, &folder)?;
        assert_eq!(list(&db, "", 0, 20)?["total"], 1);
        assert!(located_file(&db, original).is_err());
        assert!(child.join("说明.txt").is_file());
        watch::configure(&db, false)?;
        assert!(!watch::enabled(&db)?);
        crate::db::doctor(&db)?;
    }
    Ok(())
}

#[test]
fn project_watcher_does_not_take_over_an_independent_source() -> Result<()> {
    let (_temp, db, folder) = fixture()?;
    fs::write(folder.join("旧材料.txt"), "说明")?;
    refresh(&db, &folder)?;
    let p = crate::register_path(&db, &folder, None, true)?;
    assert_eq!(p["metadata"], false);
    assert!(!watch::enabled(&db)?);
    crate::files::remove_root(&db, p["root_id"].as_str().unwrap())?;
    assert_eq!(list(&db, "", 0, 10)?["total"], 1);
    Ok(())
}
