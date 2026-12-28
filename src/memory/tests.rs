use super::*;
use std::{fs, sync::atomic::AtomicBool};
use tempfile::TempDir;

pub(crate) fn lab() -> Result<(Connection, TempDir, String)> {
    let dir = tempfile::tempdir()?;
    let db = Connection::open_in_memory()?;
    db::migrate(&db)?;
    db.execute("INSERT INTO settings VALUES('mode','local')", [])?;
    let row = catalog::edit(
        &db,
        "create",
        &json!({"kind":"experiment","title":"回波之间的间隔","summary":"两次回波重叠"}),
    )?;
    let id = field(&row, "id");
    catalog::edit(
        &db,
        "event",
        &json!({"record_id":id,"kind":"failure","date_value":"2025-01-12"}),
    )?;
    attempt(&db, id, "第一次尝试无法区分", "")?;
    change_status(&db, id, "active", "paused")?;
    configure(&db, id, "required", "示波器")?;
    configure(&db, id, "blocker", "缺少带宽足够的示波器，带宽 500 MHz")?;
    let root = dir.path().join("实验室");
    fs::create_dir(&root)?;
    files::add_root(&db, &root, None)?;
    fs::write(root.join("清单.txt"), "设备清单\n示波器 1 台\n显微镜 3 台")?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    Ok((db, dir, id.into()))
}

#[test]
fn old_failure_new_instrument_and_pause_survive() -> Result<()> {
    let (db, dir, id) = lab()?;
    let preview = clues(&db, None)?;
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0]["assessment"], "同类设备出现，带宽未知");
    assert_eq!(preview[0]["locator"], "清单.txt 第 2 行");
    let key = field(&preview[0], "id");
    draft(&db, &id, "先核对型号和带宽", key)?;
    assert_eq!(questions(&db, "")?[0]["draft"], "先核对型号和带宽");
    assert_eq!(story(&db, &id)?["attempts"].as_array().unwrap().len(), 1);
    assert!(attempt(&db, &id, " ", key).is_err());
    attempt(&db, &id, "先核对型号和带宽", key)?;
    assert!(attempt(&db, &id, "重复", key).is_err());
    let story = story(&db, &id)?;
    assert_eq!(story["status"], "paused");
    assert_eq!(ws::find(&db, "先核对型号", false)?[0]["id"], id);
    assert_eq!(story["attempts"][0]["body"], "先核对型号和带宽");
    let review = annual(&db, &today()[..4])?;
    ensure!(
        review
            .iter()
            .any(|r| r["id"] == id && field(r, "trace").contains("清单.txt 第 2 行")),
        "年鉴缺少实验来源"
    );
    assert_eq!(story["attempts"][1]["body"], "第一次尝试无法区分");
    assert_eq!(ws::last(&db)?, Some(id.clone()));
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    refresh(&db, &id)?;
    assert!(clues(&db, None)?.is_empty());
    assert_eq!(
        fs::read_to_string(dir.path().join("实验室/清单.txt"))?,
        "设备清单\n示波器 1 台\n显微镜 3 台"
    );
    change_status(&db, &id, "paused", "active")?;
    assert_eq!(questions(&db, "")?[0]["status"], "active");
    Ok(())
}

#[test]
fn instructions_and_questions_are_not_inventory() -> Result<()> {
    let (db, dir, id) = lab()?;
    let root = dir.path().join("实验室");
    fs::write(
        root.join("复测步骤.md"),
        "# 复测\n2. 核对示波器型号和带宽。\n示波器 1 台到货了吗？\n采购需求 示波器 1 台\n",
    )?;
    fs::write(root.join("旧清单.txt"), "设备清单\n示波器 0 台")?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    assert_eq!(clues(&db, Some(&id))?.len(), 1);
    assert_eq!(
        db.query_row("SELECT count(*) FROM revisit_clues", [], |r| r
            .get::<_, usize>(0))?,
        1
    );
    db.execute(
        "UPDATE revisit_clues SET excerpt='核对示波器型号和带宽。'",
        [],
    )?;
    assert!(!ws::events(&db)?.iter().any(|v| v["source"] == "REVISIT"));
    refresh(&db, &id)?;
    let list = clues(&db, Some(&id))?;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["excerpt"], "示波器 1 台");
    fs::write(root.join("实验台.txt"), "设备清单\n示波器\n")?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    assert_eq!(clues(&db, Some(&id))?.len(), 2);
    Ok(())
}

#[test]
fn dismissal_later_and_material_versions() -> Result<()> {
    let (db, dir, id) = lab()?;
    let old = clues(&db, None)?.pop().unwrap();
    let key = field(&old, "id");
    respond(&db, &id, key, true)?;
    assert!(clues(&db, None)?.is_empty());
    db.execute("UPDATE revisit_clues SET revisit_after=unixepoch()-1", [])?;
    respond(&db, &id, key, false)?;
    refresh(&db, &id)?;
    assert!(clues(&db, None)?.is_empty());
    let doc = dir.path().join("实验室/清单.txt");
    fs::write(&doc, "设备清单\n示波器 1 台 带宽 100 MHz")?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    let next = clues(&db, None)?.pop().unwrap();
    assert_ne!(next["id"], key);
    assert!(field(&next, "assessment").contains("低于"));
    fs::write(&doc, "设备清单已更正")?;
    assert!(attempt(&db, &id, "旧记录", field(&next, "id")).is_err());
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    assert!(clues(&db, None)?.is_empty());
    Ok(())
}

#[test]
fn graph_cycle_manual_basis_and_original_capture() -> Result<()> {
    let (db, _tmp, id) = lab()?;
    let text = "能否测出双峰？";
    let note = ws::capture(&db, text, &id, "")?;
    assert_eq!(ideas(&db, "", &note)?[0]["loose"], 1);
    let q = promote(&db, &note, "要多宽的测量范围？")?;
    assert!(promote(&db, &note, text).is_err());
    assert_eq!(catalog::get_record(&db, &note)?["summary"], text);
    add_link(&db, &q, &id, "复测", "原始实验")?;
    let both = adjacent(&db, &q, false, "")?;
    assert_eq!(both.len(), 2);
    let edge = adjacent(&db, &q, false, "复测")?.pop().unwrap();
    assert_eq!(edge["basis"], "原始实验");
    catalog::edit(
        &db,
        "link",
        &json!({"from_id":id,"to_id":note,"relation":"启发","origin":"suggestion","confirmed":false}),
    )?;
    assert_eq!(adjacent(&db, &note, false, "")?.len(), 1);
    assert_eq!(adjacent(&db, &note, true, "")?.len(), 2);
    assert!(remove_link(&db, &note, &edge).is_err());
    remove_link(&db, &q, &edge)?;
    assert!(adjacent(&db, &q, false, "复测")?.is_empty());
    assert_eq!(catalog::get_record(&db, &q)?["summary"], text);
    Ok(())
}

#[test]
fn precision_imports_and_yearbook() -> Result<()> {
    let (db, _temp, id, plan) = crate::materials::tests::file_batch()?;
    let unknown = promote(&db, "", "日期未知的问题")?;
    db.execute(
        "UPDATE events SET precision='unknown',date_value=NULL WHERE record_id=?",
        [&unknown],
    )?;
    let list = timeline(&db, 0, "")?;
    assert!(list
        .iter()
        .any(|r| r["id"] == unknown && r["date_value"].is_null()));
    assert!(list
        .iter()
        .any(|r| r["id"] == id && r["precision"] == "year"));
    assert_eq!(
        timeline(&db, 1, "")?
            .iter()
            .filter(|x| x["kind"] == "import")
            .count(),
        1
    );
    assert_eq!(
        imports(&db, &chrono::Utc::now().date_naive().to_string())?.len(),
        2
    );
    assert!(timeline(&db, 2, "")?
        .iter()
        .any(|r| r["action"] == "QUESTION"));
    assert_eq!(annual(&db, "2025")?[0]["official"], 0);
    crate::materials::apply(&db, &plan, &[0, 1], true)?;
    let row = &annual(&db, "2025")?[0];
    assert_eq!(row["id"], id);
    assert_eq!(row["official"], 1);
    assert!(field(row, "locator").contains("第 3 行"));
    Ok(())
}

#[test]
fn observed_scope_is_explicit_and_revocable() -> Result<()> {
    let (db, temp, _) = lab()?;
    let root = &evidence_scope(&db)?[0];
    let id = field(root, "id");
    let scan = || files::scan_observed(&db, &AtomicBool::new(false), |_| {}, Some(id));
    assert_eq!(scan()?["processed"], 0);
    toggle_scope(&db, root)?;
    assert!(toggle_scope(&db, root).is_err());
    fs::write(temp.path().join("实验室/说明.txt"), "测量清单")?;
    assert_eq!(scan()?["processed"], 2);
    toggle_scope(&db, &evidence_scope(&db)?[0])?;
    assert_eq!(scan()?["processed"], 0);
    Ok(())
}
