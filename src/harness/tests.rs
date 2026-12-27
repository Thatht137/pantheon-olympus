use super::*;

fn fixture() -> Result<Connection> {
    let db = Connection::open_in_memory()?;
    crate::db::migrate(&db)?;
    db.execute_batch(
        "INSERT INTO settings VALUES('mode','local');
      INSERT INTO records(id,kind,title,privacy) VALUES('a','study','微光','request'),
      ('b','note','船帆','local'),('c','paper','夜空','request');
      INSERT INTO evidence(id,record_id,field,value,review_state) VALUES
      ('e','a','测量','合成样例','verified'),('f','a','日记','隐藏信息','pending');
      INSERT INTO inventory_sources(id,path,files) VALUES(1,'/synthetic-fixture',1);
      INSERT INTO inventory_directories VALUES(1,1,'/synthetic-fixture');
      INSERT INTO inventory_items VALUES(1,1,'日食观测.pdf',27,1);",
    )?;
    Ok(db)
}

fn share(db: &Connection, kind: &str, id: &str) -> Result<String> {
    Ok(approve(db, &preview(db, kind, id)?)?["token"]
        .as_str()
        .unwrap()
        .to_owned())
}

#[test]
fn sensitive_markers_are_rejected() {
    for marker in [
        "ghp_",
        "github_pat_",
        "sk-proj-",
        "secret=",
        "API_KEY",
        "私钥",
    ] {
        assert!(!clean(&format!("资料 {marker}sample")));
    }
    assert!(clean("调研计划 2026"));
}

#[test]
fn shared_files_respect_every_owners_privacy() -> Result<()> {
    let db = fixture()?;
    db.execute_batch(
        "INSERT INTO files VALUES('x','doc',10,'text/plain','indexed','观测记录');
         INSERT INTO records(id,kind,title) VALUES('x','file','日食观测.pdf');
         INSERT INTO record_files VALUES('x','x'),('a','x');
         INSERT INTO roots(id,path) VALUES('z','/synthetic-fixture');",
    )?;
    let path = std::path::Path::new("/synthetic-fixture").join("日食观测.pdf");
    db.execute(
        "INSERT INTO locations(file_id,path,root_id) VALUES('x',?,'z')",
        [path.to_str().unwrap()],
    )?;
    assert!(preview(&db, "file", "1").is_ok());
    share(&db, "text", "a")?;
    db.execute("INSERT INTO record_files VALUES('b','x')", [])?;
    assert!(preview(&db, "file", "1").is_err());
    assert_eq!(collect(&db, "", 1)?["materials"], json!([]));
    db.execute("UPDATE records SET privacy='request' WHERE id='b'", [])?;
    assert!(preview(&db, "text", "a").is_ok());
    db.execute("INSERT INTO tags VALUES('b','私密')", [])?;
    assert!(preview(&db, "text", "a").is_err());
    assert!(preview(&db, "file", "1").is_err());
    db.execute("DELETE FROM record_files WHERE record_id='b'", [])?;
    files::inventory::link(&db, "b", 1)?;
    assert!(preview(&db, "text", "a").is_err());
    assert!(preview(&db, "file", "1").is_err());
    Ok(())
}

#[test]
fn empty_default_and_one_time_scope() -> Result<()> {
    let db = fixture()?;
    assert_eq!(collect(&db, "", 5)?["materials"], json!([]));
    assert!(preview(&db, "record", "b").is_err());
    let token = share(&db, "record", "a")?;
    assert_eq!(collect(&db, "船帆", 5)?["materials"], json!([]));
    let out = collect(&db, "微光", 5)?;
    assert_eq!(out["materials"][0]["ticket"], token);
    assert!(out.to_string().contains("合成样例") && !out.to_string().contains("隐藏信息"));
    assert_eq!(collect(&db, "", 5)?["materials"], json!([]));
    let args = json!({"ticket":token,"action":"tag","value":"光谱"});
    assert!(propose(&db, &json!({"ticket":token,"action":"move","value":"目标"})).is_err());
    assert!(propose(
        &db,
        &json!({"ticket":token,"action":"tag","value":"可见","path":"目标"})
    )
    .is_err());
    propose(&db, &args)?;
    assert!(propose(&db, &args).is_err());
    assert_eq!(catalog::search(&db, "tag:光谱")?, json!([]));
    let plan = review(&db, &token)?;
    apply(&db, &plan)?;
    assert!(apply(&db, &plan).is_err());
    assert_eq!(catalog::search(&db, "tag:光谱")?[0]["id"], "a");
    Ok(())
}

#[test]
fn stale_and_restricted_materials_are_never_delivered() -> Result<()> {
    let db = fixture()?;
    let plan = preview(&db, "record", "a")?;
    db.execute("UPDATE records SET title='新题目' WHERE id='a'", [])?;
    assert!(approve(&db, &plan).is_err());
    share(&db, "record", "a")?;
    db.execute("UPDATE handoffs SET expires=0", [])?;
    assert_eq!(collect(&db, "", 5)?["materials"], json!([]));
    share(&db, "record", "a")?;
    db.execute("UPDATE records SET privacy='local' WHERE id='a'", [])?;
    assert_eq!(collect(&db, "", 5)?["materials"], json!([]));
    let token = share(&db, "record", "c")?;
    revoke(&db, &token)?;
    assert_eq!(collect(&db, "", 5)?["materials"], json!([]));
    db.execute("INSERT INTO tags VALUES('c','私密')", [])?;
    assert!(preview(&db, "record", "c").is_err());
    db.execute("UPDATE settings SET value='demo' WHERE key='mode'", [])?;
    assert!(preview(&db, "file", "1").is_err());
    assert!(collect(&db, "", 5).is_err());
    Ok(())
}

#[test]
fn inventory_classification_creates_one_reference_after_review() -> Result<()> {
    let db = fixture()?;
    let token = share(&db, "file", "1")?;
    let data = collect(&db, "", 5)?.to_string();
    assert!(data.contains("日食观测.pdf") && !data.contains("synthetic-fixture"));
    propose(
        &db,
        &json!({"ticket":token,"action":"classify","category":"study","value":"天文观测"}),
    )?;
    assert_eq!(files::inventory::collection(&db, "", "", 0, 1)?["total"], 0);
    let plan = review(&db, &token)?;
    let mut changed = plan.clone();
    changed["suggestion"]["value"] = "篡改".into();
    assert!(apply(&db, &changed).is_err());
    let record = apply(&db, &plan)?;
    assert_eq!(
        catalog::get_record(&db, value(&record, "id")?)?["originals"],
        1
    );
    assert_eq!(files::inventory::count(&db)?, 1);
    assert!(preview(&db, "file", "1").is_err());
    assert!(!db.prepare("SELECT 1 FROM operations")?.exists([])?);
    Ok(())
}

#[test]
fn file_batches_are_reviewed_and_applied_atomically() -> Result<()> {
    let db = fixture()?;
    db.execute(
        "INSERT INTO inventory_items VALUES(2,1,'月食观测.pdf',40,1)",
        [],
    )?;
    assert!(preview(&db, "file", "1,1").is_err());
    assert!(preview(&db, "file", "1,02").is_err());
    let token = share(&db, "file", "1,2")?;
    let batch = collect(&db, "月食", 1)?;
    assert_eq!(
        batch["materials"][0]["content"]["files"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    propose(
        &db,
        &json!({"ticket":token,"action":"classify","category":"study","value":"天体观测"}),
    )?;
    let plan = review(&db, &token)?;
    assert_eq!(plan["files"][1]["name"], "月食观测.pdf");
    db.execute("UPDATE inventory_items SET size=33 WHERE id=2", [])?;
    assert!(apply(&db, &plan).is_err());
    assert_eq!(files::inventory::collection(&db, "", "", 0, 5)?["total"], 0);
    db.execute("UPDATE inventory_items SET size=40 WHERE id=2", [])?;
    let id = apply(&db, &plan)?;
    assert_eq!(catalog::get_record(&db, value(&id, "id")?)?["originals"], 2);
    Ok(())
}

#[test]
fn local_excerpt_requires_explicit_selection_and_unchanged_source() -> Result<()> {
    let db = fixture()?;
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("观测资料");
    std::fs::create_dir(&input)?;
    let file = input.join("观测笔记.txt");
    let sample = "测试摘录".repeat(780);
    std::fs::write(&file, &sample)?;
    files::inventory::index(&db, &input, &std::sync::atomic::AtomicBool::new(false))?;
    let id = files::inventory::list(&db, "观测笔记", 0, 5)?["rows"][0]["id"].to_string();
    assert!(!preview(&db, "file", &id)?.to_string().contains("测试摘录"));
    let plan = preview(&db, "excerpt", &id)?;
    assert_eq!(value(&plan["content"], "excerpt")?.chars().count(), 2048);
    approve(&db, &plan)?;
    std::fs::write(&file, "新的内容")?;
    assert_eq!(collect(&db, "", 2)?["materials"], json!([]));
    assert!(preview(&db, "excerpt", "1").is_err());
    let stored: i64 = db.query_row("SELECT count(*) FROM files WHERE body!=''", [], |r| {
        r.get(0)
    })?;
    assert_eq!(stored, 0);
    Ok(())
}

#[test]
fn revoked_material_does_not_return_after_reenabling_access() -> Result<()> {
    let db = fixture()?;
    share(&db, "record", "a")?;
    db.execute("UPDATE records SET privacy='local' WHERE id='a'", [])?;
    db.execute("UPDATE records SET privacy='request' WHERE id='a'", [])?;
    assert!(queue(&db)?.is_empty());
    Ok(())
}

#[test]
fn excerpts_are_opt_in_and_rechecked_before_review() -> Result<()> {
    let db = fixture()?;
    db.execute_batch(
        "INSERT INTO files VALUES('x','synthetic',10,'text/plain','indexed','受限摘录');
       INSERT INTO record_files VALUES('a','x');
       INSERT INTO roots(id,path) VALUES('z','/fixture');
       INSERT INTO locations(file_id,path,root_id) VALUES('x','/fixture/a.txt','z');",
    )?;
    assert!(!preview(&db, "record", "a")?
        .to_string()
        .contains("受限摘录"));
    let token = share(&db, "text", "a")?;
    assert!(collect(&db, "", 5)?.to_string().contains("受限摘录"));
    propose(
        &db,
        &json!({"ticket":token,"action":"note","value":"光强有变化"}),
    )?;
    let plan = review(&db, &token)?;
    db.execute("UPDATE files SET body='内容已改变'", [])?;
    assert!(apply(&db, &plan).is_err());
    db.execute("UPDATE files SET body='password=fixture'", [])?;
    assert!(preview(&db, "text", "a").is_err());
    Ok(())
}

#[test]
fn separate_groups_use_only_approved_positions_and_require_review() -> Result<()> {
    let db = fixture()?;
    db.execute_batch(
        "INSERT INTO inventory_items VALUES(2,1,'演示证书.pdf',40,1),(3,1,'未决.txt',9,1);",
    )?;
    let token = share(&db, "file", "1,2,3")?;
    collect(&db, "", 1)?;
    let mut draft = json!({"ticket":token,"action":"organize","value":"分为两组","groups":[
        {"category":"study","title":"观测","files":[1]},
        {"category":"exhibit","title":"证书","files":[2]}
    ]});
    for invalid in [
        json!([]),
        json!([1]),
        json!([2, 2]),
        json!([0]),
        json!([4]),
        json!(["2"]),
    ] {
        draft["groups"][1]["files"] = invalid;
        assert!(propose(&db, &draft).is_err());
    }
    draft["groups"][1]["files"] = json!([2]);
    propose(&db, &draft)?;
    let plan = review(&db, &token)?;
    assert_eq!(plan["files"][0]["group"], "观测");
    assert!(plan["files"][2]["group"].is_null());
    assert_eq!(files::inventory::collection(&db, "", "", 0, 5)?["total"], 0);
    db.execute("UPDATE inventory_items SET size=41 WHERE id=2", [])?;
    assert!(apply(&db, &plan).is_err());
    db.execute("UPDATE inventory_items SET size=40 WHERE id=2", [])?;
    let created = apply(&db, &plan)?;
    assert_eq!(created["groups"].as_array().unwrap().len(), 2);
    assert_eq!(files::inventory::collection(&db, "", "", 0, 5)?["total"], 2);
    assert_eq!(
        files::inventory::collection(&db, "", "未决", 0, 5)?["total"],
        0
    );
    Ok(())
}
