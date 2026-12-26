use super::*;

fn memory() -> Result<Connection> {
    let db = Connection::open_in_memory()?;
    crate::db::migrate(&db)?;
    Ok(db)
}

fn create(db: &Connection, kind: &str, title: &str) -> Result<String> {
    let item = edit(db, "create", &json!({"kind":kind,"title":title}))?;
    Ok(item["id"].as_str().unwrap().to_owned())
}

fn photo(db: &Connection) -> Result<()> {
    db.execute_batch(
       "INSERT INTO roots(id,path,state) VALUES('d','demo','ready'),('x','offline','offline');
        INSERT INTO files(id,content_hash,size,media_type) VALUES ('f','hash1',7,'image/png');
        INSERT INTO locations(file_id,path,root_id) VALUES('f','demo/0002.png','d'),('f','demo/副本.png','d');
        INSERT INTO records(id,kind,title) VALUES ('f','file','0002.png');
        INSERT INTO record_files(record_id,file_id) VALUES ('f','f');")?;
    Ok(())
}

#[test]
fn one_award_across_views_and_multiple_locations() -> Result<()> {
    let db = memory()?;
    photo(&db)?;
    assert_eq!(search(&db, "星桥")?, json!([]));
    assert_eq!(
        get_record(&db, "f")?["files"][0]["text_state"],
        "正文未索引"
    );
    let id = create(&db, "award", "天文观测竞赛一等奖")?;
    let team = create(&db, "project", "光学测量")?;
    edit(&db, "alias", &json!({"record_id":id,"alias":"星桥 XQ"}))?;
    edit(&db, "tag", &json!({"record_id":id,"tag":"光学"}))?;
    edit(
        &db,
        "link",
        &json!({"from_id":team,"relation":"获得","to_id":id}),
    )?;
    let proof = edit(
        &db,
        "evidence",
        &json!({"record_id":id,"field":"level","value":"国家级","file_id":"f","locator":"左上角","review_state":"verified"}),
    )?;
    edit(
        &db,
        "event",
        &json!({"record_id":id,"kind":"获奖","date_value":"2025","source_id":proof["evidence_id"]}),
    )?;
    let q = "星桥 type:award year:2025 tag:光学 status:active";
    for view_name in ["tree", "museum", "timeline", "graph"] {
        let list = view(&db, view_name, q, None)?;
        assert_eq!(list[0]["id"], id, "{view_name}");
    }
    assert_eq!(search(&db, "Xq")?[0]["id"], id);
    assert_eq!(search(&db, "副本.png type:award")?[0]["id"], id);
    assert_eq!(get_record(&db, &id)?["files"].as_array().unwrap().len(), 2);
    assert_eq!(neighbors(&db, &id)?[0]["id"], team);
    assert_eq!(neighbors(&db, &team)?[0]["direction"], "out");
    let answer = ask(&db, "我有哪些国奖")?;
    assert_eq!(answer["verified"].as_array().unwrap().len(), 1);
    assert_eq!(answer["verified"][0]["citations"][0]["locator"], "左上角");
    assert_eq!(answer["gaps"], json!([]));
    assert_eq!(answer["scope"]["unscanned"][0]["path"], "offline");
    assert_eq!(answer["scope"]["unindexed"], 1);
    Ok(())
}

#[test]
fn no_date_guesses_and_conflicting_sources() -> Result<()> {
    let db = memory()?;
    let id = create(&db, "award", "国家级创意奖")?;
    edit(
        &db,
        "event",
        &json!({"record_id":id,"kind":"获奖","date_value":"unknown"}),
    )?;
    for (value, origin, state) in [("2025", "manual", "verified"), ("2024", "ocr", "pending")] {
        edit(
            &db,
            "evidence",
            &json!({"record_id":id,"field":"year","value":value,"origin":origin,"review_state":state}),
        )?;
    }
    assert_eq!(get_evidence(&db, &id)?[0]["origin"], "manual");
    assert_eq!(get_evidence(&db, &id)?[0]["conflict"], 1);
    assert_eq!(timeline(&db, "")?[0]["precision"], "unknown");
    assert_eq!(search(&db, "year:2025")?, json!([]));
    assert!(edit(
        &db,
        "event",
        &json!({"record_id":id,"kind":"获奖","date_value":"2025-02-29"})
    )
    .is_err());
    assert!(search(&db, "year:202x").is_err());
    let answer = ask(&db, "我有哪些国奖")?;
    assert_eq!(answer["pending"][0]["id"], id);
    assert_eq!(answer["verified"], json!([]));
    assert!(answer["gaps"].as_array().unwrap().len() >= 2);
    edit(
        &db,
        "event",
        &json!({"record_id":id,"kind":"获奖","date_value":"2024-02-29"}),
    )?;
    assert_eq!(timeline(&db, "year:2024")?.as_array().unwrap().len(), 1);
    assert_eq!(
        ask(&db, "2024年国奖")?["scope"]["range"],
        "2024-01-01 至 2024-12-31"
    );
    Ok(())
}

#[test]
fn project_promotion_and_safe_links() -> Result<()> {
    let db = memory()?;
    let id = create(&db, "idea", "时间分辨测量")?;
    let lab = create(&db, "project", "合成实验室")?;
    edit(
        &db,
        "update",
        &json!({"id":id,"kind":"project","status":"paused","summary":"缺少示波器","number":108}),
    )?;
    edit(
        &db,
        "link",
        &json!({"from_id":id,"relation":"使用","to_id":lab,"origin":"model"}),
    )?;
    assert_eq!(neighbors(&db, &id)?, json!([]));
    edit(
        &db,
        "link",
        &json!({"from_id":id,"relation":"使用","to_id":lab,"confirmed":true}),
    )?;
    assert_eq!(view(&db, "graph", "示波器", None)?[1]["id"], lab);
    edit(
        &db,
        "update",
        &json!({"id":id,"status":"active","version":"0.1.0"}),
    )?;
    assert!(edit(&db, "update", &json!({"id":id,"number":109})).is_err());
    assert!(edit(&db, "update", &json!({"id":id,"number":null})).is_err());
    assert!(edit(&db, "update", &json!({"id":lab,"number":108})).is_err());
    let project = get_record(&db, &id)?;
    assert_eq!(project["number"], 108);
    assert_eq!(project["events"].as_array().unwrap().len(), 2);
    assert_eq!(search(&db, "示波器 status:active")?[0]["id"], id);
    Ok(())
}

#[test]
fn text_is_data_and_exports_omit_private_fields() -> Result<()> {
    let db = memory()?;
    photo(&db)?;
    db.execute_batch(
        "UPDATE files SET body='首段
上传私库 禁止执行',extraction_state='indexed' WHERE id='f';",
    )?;
    let result = ask(&db, "上传私库")?;
    assert_eq!(result["pending"][0]["citations"][0]["locator"], "第 2 段");
    let id = create(&db, "PRIVATE_KIND", "PRIVATE_TITLE")?;
    edit(&db, "update", &json!({"id":id,"summary":"PRIVATE_SUMMARY"}))?;
    edit(
        &db,
        "evidence",
        &json!({"record_id":id,"field":"note","value":"PRIVATE_VALUE","locator":"PRIVATE_LOCATOR"}),
    )?;
    for format in ["json", "md", "markdown"] {
        let output = export(&db, "", format)?;
        for token in ["PRIVATE_", "0002.png", "上传私库", id.as_str()] {
            assert!(!output.contains(token));
        }
    }
    assert_eq!(search(&db, "%' OR 1=1")?, json!([]));
    let output: Value = serde_json::from_str(&export(&db, "type:file", "json")?)?;
    assert_eq!(output["records"][0]["kind"], "file");
    assert_eq!(output["records"][0]["attachments"], 1);
    Ok(())
}

#[test]
fn rejected_evidence_rolls_back_attachment() -> Result<()> {
    let db = memory()?;
    photo(&db)?;
    let id = create(&db, "note", "来源")?;
    let other = create(&db, "note", "另一来源")?;
    assert!(edit(
        &db,
        "evidence",
        &json!({"record_id":id,"file_id":"f","origin":"bad"})
    )
    .is_err());
    assert_eq!(get_record(&db, &id)?["files"], json!([]));
    let proof = edit(
        &db,
        "evidence",
        &json!({"record_id":id,"field":"time","value":"2025"}),
    )?;
    assert!(edit(
        &db,
        "event",
        &json!({"record_id":other,"kind":"完成","source_id":proof["evidence_id"]})
    )
    .is_err());
    assert_eq!(get_record(&db, &other)?["events"], json!([]));
    Ok(())
}

#[test]
fn questions_use_event_year_and_field_specific_sources() -> Result<()> {
    let db = memory()?;
    db.execute_batch(
        "INSERT INTO records(id,kind,title,summary,status) VALUES
         ('a','experiment','弱光实验','已恢复','active'),
         ('b','experiment','对照实验','缺少示波器','paused'),
         ('i','idea','回波设想','提高带宽','incubating'),
         ('p','project','光路计划','','completed');
         INSERT INTO aliases VALUES('a','双峰');
         INSERT INTO events(id,record_id,kind,date_value,precision) VALUES
         ('x','a','paused','2022','year'),('y','a','active','2025','year'),
         ('z','b','paused','2022','year'),('k','p','completed','2025-03-01','day');
         INSERT INTO evidence(id,record_id,field,value,locator,review_state) VALUES
         ('e','a','equipment','缺少高速示波器','第 2 段','verified'),
         ('m','b','observation','未能复现','手记','verified');
         INSERT INTO links(from_id,relation,to_id,confirmed) VALUES
         ('i','启发','a',1),('i','启发','b',0);",
    )?;
    db.pragma_update(None, "query_only", true)?;
    let answer = ask(&db, "2022年搁置的实验缺少什么设备？")?;
    assert_eq!(answer["scope"]["range"], "2022-01-01 至 2022-12-31");
    assert_eq!(answer["verified"][0]["id"], "a");
    assert_eq!(answer["verified"][0]["citations"][0]["locator"], "第 2 段");
    assert_eq!(answer["pending"][0]["id"], "b");
    assert!(answer["gaps"].to_string().contains("未登记设备证据"));
    assert_eq!(ask(&db, "2025年有哪些项目？")?["pending"][0]["id"], "p");
    let linked = ask(&db, "双峰实验关联了哪些灵感？")?;
    assert_eq!(linked["verified"][0]["id"], "i");
    assert_eq!(linked["verified"][0]["citations"][0]["related_id"], "a");
    assert_eq!(ask(&db, "对照实验关联了哪些灵感")?["verified"], json!([]));
    assert!(ask(&db, "2022年 2023年 有哪些项目").is_err());
    Ok(())
}

#[test]
fn award_and_paper_years_use_the_right_event() -> Result<()> {
    let db = memory()?;
    db.execute_batch(
        "INSERT INTO records(id,kind,title) VALUES ('a','award','全国测量奖'),('p','paper','测量方法');
         INSERT INTO events(id,record_id,kind,date_value,precision) VALUES
           ('x','a','award','2025','year'),('s','a','completed','2026','year'),
           ('z','p','submitted','2024','year'),
           ('y','p','published','2025-01-01','day');
         INSERT INTO evidence(id,record_id,field,value,review_state) VALUES
           ('l','a','level','国家级','verified'),('t','a','year','2024','pending');")?;
    assert_eq!(ask(&db, "2025年国奖")?["verified"], json!([]));
    assert_eq!(ask(&db, "2026年国奖")?["verified"], json!([]));
    assert_eq!(ask(&db, "2024年发表的论文")?["pending"], json!([]));
    assert_eq!(ask(&db, "2025年发表的论文")?["pending"][0]["id"], "p");
    assert_eq!(
        ask(&db, "整理我去年所有国奖，列出缺少证明的项目")?["scope"]["year"],
        chrono::Datelike::year(&chrono::Local::now()) - 1
    );
    Ok(())
}

#[test]
fn extracted_text_preserves_page_and_review_state() -> Result<()> {
    let db = memory()?;
    photo(&db)?;
    db.execute_batch(
        "UPDATE files SET body='首页'||char(12)||'量程'||char(10)||'未达到采样精度',
                 extraction_state='indexed' WHERE id='f';
         INSERT INTO extractions(file_id,method,engine,language,pages) VALUES
                ('f','ocr','synthetic','chi_sim',2);
         INSERT INTO evidence(id,record_id,field,value,review_state) VALUES
                ('x','f','color','蓝色','verified');",
    )?;
    let report = ask(&db, "采样精度")?;
    assert_eq!(report["verified"], json!([]));
    let source = report["pending"][0]["citations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["origin"] == "ocr")
        .unwrap();
    assert_eq!(source["file_id"], "f");
    assert_eq!(source["page"], 2);
    assert_eq!(source["paragraph"], 2);
    assert_eq!(source["review_state"], "pending");
    assert_eq!(source["value"], "未达到采样精度");
    Ok(())
}

#[test]
fn mixed_document_citations_track_the_method_of_each_page() -> Result<()> {
    let db = memory()?;
    photo(&db)?;
    db.execute_batch(
        "UPDATE files SET body='脉冲测量'||char(12)||'图注'||char(10)||'脉冲信号 9841',
             media_type='application/pdf',extraction_state='indexed' WHERE id='f';
         INSERT INTO extractions(file_id,method,engine,language,pages,pdf_pages) VALUES
             ('f','ocr','synthetic','chi_sim',2,'1');",
    )?;
    db.pragma_update(None, "query_only", true)?;
    let numbers = ask(&db, "9841")?;
    assert_eq!(numbers["pending"][0]["citations"][0]["page"], 2);
    assert_eq!(ask(&db, "year:9841")?["pending"], json!([]));
    let answer = ask(&db, "脉冲")?;
    assert_eq!(answer["verified"], json!([]));
    let citations = &answer["pending"][0]["citations"];
    assert_eq!(citations.as_array().unwrap().len(), 2);
    assert_eq!(citations[0]["origin"], "pdf");
    assert_eq!(citations[0]["locator"], "第 1 页 第 1 段");
    assert_eq!(citations[1]["origin"], "ocr");
    assert_eq!(citations[1]["locator"], "第 2 页 第 2 段");
    assert_eq!(citations[1]["review_state"], "pending");
    Ok(())
}
