use super::*;
use std::{fs, sync::atomic::AtomicBool};
use tempfile::TempDir;

pub(crate) fn file_batch() -> Result<(Connection, TempDir, String, Value)> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("Documents");
    fs::create_dir(&dir)?;
    let db = Connection::open_in_memory()?;
    db::migrate(&db)?;
    db.execute("INSERT INTO settings VALUES('mode','local')", [])?;
    let mut selected = String::new();
    for year in [2024, 2025] {
        let id = catalog::edit(&db, "create", &json!({"kind":"award","title":"星桥挑战赛"}))?["id"]
            .as_str()
            .unwrap()
            .to_owned();
        catalog::edit(
            &db,
            "event",
            &json!({"record_id":id,"kind":"award","date_value":year.to_string()}),
        )?;
        if year == 2025 {
            catalog::edit(&db, "alias", &json!({"record_id":id,"alias":"SB25"}))?;
            selected = id
        }
    }
    fs::write(dir.join("001.bmp"), b"BM\x00\x00example")?;
    fs::copy(dir.join("001.bmp"), dir.join("copy.bmp"))?;
    fs::write(
        dir.join("公示.txt"),
        "获奖结果\n\n2025 星桥挑战赛 SB25 | 国家级 | 一等奖 | 附件 001.bmp\n",
    )?;
    files::add_root(&db, &dir, None)?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    let queue = queue(&db, false)?;
    let group = queue
        .iter()
        .find(|g| g["case"] == 1)
        .context("未发现来源")?;
    let plan = check(&db, field(group, "id"), None)?;
    Ok((db, temp, selected, plan))
}
fn selection(plan: &Value) -> Vec<usize> {
    plan["fields"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(field(r, "field"), "level" | "grade"))
        .map(|(i, _)| i)
        .collect()
}

#[test]
fn certificate_copies_year_export_and_undo() -> Result<()> {
    let (db, temp, id, plan) = file_batch()?;
    assert_eq!(plan["subject"], id);
    assert_eq!(plan["locator"], "公示 第 3 行");
    assert_eq!(plan["files"].as_array().unwrap().len(), 3);
    for q in ["SB25", "国奖 2025", "001.bmp"] {
        assert!(
            ws::find(&db, q, false)?.iter().any(|v| v["case"] == 1),
            "{q}"
        );
    }
    let root = branches(&db, 0)?[0]["id"].as_str().unwrap().to_owned();
    let docs = children(&db, 0, &root, &root, "001")?;
    let image = inspect(&db, &docs[0])?;
    assert_eq!(image["originals"], 2);
    assert_eq!(ws::stats(&db)?[3], 0);
    assert!(apply(&db, &plan, &[], true).is_err());
    assert_eq!(apply(&db, &plan, &selection(&plan), true)?, id);
    assert!(apply(&db, &plan, &selection(&plan), true).is_err());
    assert_eq!(ws::stats(&db)?[3], 1);
    assert_eq!(exhibits(&db, "星桥")?.len(), 2);
    assert_eq!(exhibits(&db, "SB25")?[0]["originals"], 3);
    collect(&db, &id)?;
    let preview = export_text(&db)?;
    assert!(preview.contains("国家级") && preview.contains("一等奖"));
    assert!(!preview.contains(&id) && !preview.contains(".bmp") && !preview.contains(&root));
    let dest = temp.path().join("works.md");
    write_export(&db, &preview, &dest)?;
    assert!(write_export(&db, &preview, &dest).is_err());
    assert_eq!(fs::read_to_string(dest)?, preview);
    let rollback = reverse(&db, Some(&id))?;
    undo(&db, &rollback)?;
    assert_eq!(ws::stats(&db)?[3], 0);
    assert!(export_text(&db).is_err());
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    assert!(!queue(&db, false)?.iter().any(|r| r["case"] == 1));
    db.execute("DELETE FROM material_groups", [])?;
    assert!(!ws::find(&db, "001.bmp", true)?.is_empty());
    for name in ["001.bmp", "copy.bmp"] {
        assert_eq!(
            fs::read(temp.path().join("Documents").join(name))?,
            b"BM\x00\x00example"
        );
    }
    Ok(())
}

#[test]
fn modified_source_and_later_user_edit_block_old_buttons() -> Result<()> {
    let (db, temp, id, plan) = file_batch()?;
    fs::write(temp.path().join("Documents/公示.txt"), "内容已改变")?;
    assert!(apply(&db, &plan, &selection(&plan), true).is_err());
    assert!(catalog::get_evidence(&db, &id)?
        .as_array()
        .unwrap()
        .is_empty());
    let (db, _tmp, id, plan) = file_batch()?;
    apply(&db, &plan, &selection(&plan), true)?;
    let before = reverse(&db, None)?;
    catalog::edit(&db, "update", &json!({"id":id,"title":"新标题"}))?;
    assert!(!reverse(&db, None)?["changed"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(undo(&db, &before).is_err());
    assert_eq!(catalog::get_record(&db, &id)?["title"], "新标题");
    Ok(())
}

#[test]
fn deferred_conflicts_ignored_and_sensitive_fields() -> Result<()> {
    let (db, _temp, id, plan) = file_batch()?;
    let group = field(&plan, "id");
    decision(&db, &plan, "deferred", 1)?;
    assert!(!queue(&db, false)?.iter().any(|r| r["id"] == group));
    db.execute("UPDATE material_groups SET until_time=unixepoch()-1", [])?;
    assert!(queue(&db, false)?.iter().any(|r| r["id"] == group));
    let next = check(&db, group, None)?;
    decision(&db, &next, "ignored", 0)?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    assert!(!queue(&db, false)?.iter().any(|r| r["id"] == group));
    let existing = check(&db, group, None)?;
    decision(&db, &existing, "open", 0)?;
    for (k, v) in [("level", "省级"), ("contribution", "test@example.org")] {
        catalog::edit(
            &db,
            "evidence",
            &json!({"record_id":id,"field":k,"value":v,"review_state":"verified"}),
        )?;
    }
    assert_eq!(ws::stats(&db)?[3], 0);
    let current = check(&db, group, None)?;
    assert!(apply(&db, &current, &selection(&current), true).is_err());
    decision(&db, &current, "ignored", 0)?;
    assert_eq!(ws::stats(&db)?[3], 1);
    assert!(!summary(&db, &id)?.contains("@"));
    Ok(())
}

#[test]
fn new_location_keeps_versions_and_rechecks_content() -> Result<()> {
    let (db, temp, _id, plan) = file_batch()?;
    let image = field(&plan["files"][1], "file_id");
    let base = files::normalized(temp.path())?;
    let at = base.join("Documents/另存.bmp");
    fs::write(&at, b"BM\x00\x00example")?;
    let preview = files::inspect_location(&db, image, &at)?;
    fs::write(&at, b"other")?;
    assert!(files::accept_location(&db, &preview).is_err());
    let changed = files::inspect_location(&db, image, &at)?;
    assert_ne!(changed["actual"], changed["expected"]);
    assert!(files::accept_location(&db, &changed).is_err());
    let outside = base.join("other.bmp");
    fs::write(&outside, b"BM\x00\x00example")?;
    assert!(files::inspect_location(&db, image, &outside).is_err());
    fs::write(&at, b"BM\x00\x00example")?;
    files::accept_location(&db, &files::inspect_location(&db, image, &at)?)?;
    files::verify_source(&db, image, at.to_str().unwrap()).context("混合路径校验")?;
    files::verify_source(&db, image, field(&preview, "path")).context("预览路径校验")?;
    assert_eq!(
        inspect(&db, &json!({"id":image,"kind":"file"}))?["originals"],
        3
    );
    Ok(())
}

#[test]
fn cross_year_and_submission_are_not_accepted() -> Result<()> {
    let (db, _temp, id, plan) = file_batch()?;
    let other = exhibits(&db, "2024")?.pop().context("没有旧年度")?;
    assert_ne!(other["id"], id);
    let wrong = check(&db, field(&plan, "id"), Some(field(&other, "id")))?;
    let year = wrong["fields"]
        .as_array()
        .unwrap()
        .iter()
        .position(|x| x["field"] == "year")
        .unwrap();
    assert!(apply(&db, &wrong, &[year], true).is_err());
    let paper = catalog::edit(&db, "create", &json!({"kind":"paper","title":"假设检验"}))?;
    catalog::edit(
        &db,
        "evidence",
        &json!({"record_id":paper["id"],"field":"stage","value":"送审","review_state":"verified"}),
    )?;
    assert_eq!(ws::stats(&db)?[3], 0);
    Ok(())
}
