use super::{filter, get_evidence, neighbors, rows, search, valid_year};
use crate::journal;
use anyhow::{bail, ensure, Result};
use chrono::{Datelike, Local};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

struct Question {
    query: String,
    year: Option<i32>,
    kind: String,
    topic: &'static str,
    related: Option<&'static str>,
    stage: Option<&'static str>,
    missing: bool,
}

fn set_year(year: &mut Option<i32>, value: &str) -> Result<()> {
    ensure!(valid_year(value), "年份应为 YYYY");
    let y = value.parse()?;
    ensure!(year.is_none_or(|last| last == y), "请一次指定一个年份");
    *year = Some(y);
    Ok(())
}

fn contains(text: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|s| text.contains(s))
}

fn scope(q: &str) -> Result<Question> {
    let mut year = None;
    let mut kind = String::new();
    let mut stage = None;
    let mut filters = Vec::new();
    let mut words = Vec::new();
    for token in q
        .trim()
        .trim_end_matches(['?', '？', '。'])
        .split_whitespace()
    {
        match token.split_once(':') {
            Some(("year", s)) => set_year(&mut year, s)?,
            Some(("type", s)) => {
                ensure!(!s.is_empty(), "type 筛选值不能为空");
                kind = s.to_ascii_lowercase();
            }
            Some(("tag" | "status", _)) => filters.push(token.to_owned()),
            _ if valid_year(token)
                && !token.starts_with('0')
                && q.split_whitespace().nth(1).is_some() =>
            {
                set_year(&mut year, token)?
            }
            _ => words.push(token),
        }
    }
    let mut text = words.join(" ");
    for (word, delta) in [("今年", 0), ("去年", 1), ("前年", 2)] {
        if text.contains(word) {
            set_year(&mut year, &(Local::now().year() - delta).to_string())?;
            text = text.replace(word, " ");
        }
    }
    for (end, _) in text.clone().rmatch_indices('年') {
        let Some(candidate) = text.get(end.saturating_sub(4)..end) else {
            continue;
        };
        if valid_year(candidate) {
            set_year(&mut year, candidate)?;
            text.replace_range(end - 4..end + '年'.len_utf8(), " ");
        }
    }
    let national = contains(
        &text,
        &["国奖", "国家级奖", "国家奖学金", "全国奖", "国家级荣誉"],
    ) || text.trim() == "国家级";
    let missing = contains(&text, &["缺", "不足", "没有", "尚无"]);
    let equipment = contains(&text, &["设备", "仪器"]) || (missing && text.contains("实验"));
    let links = contains(
        &text,
        &[
            "关联",
            "相关",
            "有关",
            "启发",
            "源自",
            "对应",
            "来自",
            "原始想法",
        ],
    );
    let nouns = [
        ("灵感", "idea"),
        ("想法", "idea"),
        ("设想", "idea"),
        ("实验", "experiment"),
        ("项目", "project"),
        ("论文", "paper"),
        ("笔记", "note"),
        ("成果", "achievement"),
        ("奖项", "award"),
        ("获奖", "award"),
        ("荣誉", "award"),
        ("发现", "discovery"),
        ("经历", "experience"),
        ("文件", "file"),
        ("平台", "platform"),
    ];
    let mut mentions: Vec<_> = nouns
        .iter()
        .filter_map(|(s, k)| text.rfind(*s).map(|at| (at, *k)))
        .collect();
    mentions.sort_unstable();
    let related = if links && !mentions.is_empty() {
        let first = text.find("哪些").is_some_and(|i| i < mentions[0].0);
        Some(
            mentions
                .remove(if first { 0 } else { mentions.len() - 1 })
                .1,
        )
    } else {
        None
    };
    let natural = national
        || related.is_some()
        || equipment
        || (year.is_some() && contains(&text, &["哪些", "档案", "整理", "记录", "列出"]))
        || (!mentions.is_empty()
            && (year.is_some()
                || contains(
                    &text,
                    &[
                        "哪些", "整理", "列出", "查看", "查找", "所有", "多少", "什么", "盘点",
                        "我的", "搁置", "获奖", "发表", "投稿", "归档", "完成",
                    ],
                )
                || nouns.iter().any(|(name, _)| text.trim() == *name)));
    let topic = if related.is_some() {
        "related"
    } else if national {
        "national"
    } else if equipment {
        "equipment"
    } else {
        "records"
    };
    if natural {
        if kind.is_empty() {
            kind = if national {
                "award"
            } else if equipment && related.is_none() {
                "experiment"
            } else {
                mentions.last().map_or("", |(_, k)| *k)
            }
            .to_owned();
        }
        for (word, status) in [
            ("搁置", "paused"),
            ("暂停", "paused"),
            ("完成", "completed"),
            ("归档", "archived"),
            ("活跃", "active"),
            ("发表", "published"),
            ("投稿", "submitted"),
            ("送审", "review"),
            ("接收", "accepted"),
        ] {
            if text.contains(word) {
                text = text.replace(word, " ");
                if year.is_some() || kind == "paper" {
                    stage = Some(status);
                } else {
                    filters.push(format!("status:{status}"));
                }
            }
        }
        for (noun, _) in nouns {
            text = text.replace(noun, " ");
        }
        for word in [
            "国家奖学金",
            "国家级",
            "全国奖",
            "国奖",
            "证明材料",
            "缺少证明",
            "没有证明",
            "缺证明",
            "缺少",
            "缺乏",
            "缺什么",
            "缺哪些",
            "缺设备",
            "缺的",
            "缺",
            "不足",
            "没有",
            "尚无",
            "设备",
            "仪器",
            "相关",
            "关联",
            "有关",
            "启发",
            "源自",
            "对应",
            "来自",
            "原始",
            "哪些",
            "多少",
            "为什么",
            "什么",
            "哪几项",
            "整理",
            "列出",
            "查看",
            "查找",
            "盘点",
            "请问",
            "所有",
            "全部",
            "因为",
            "为何",
            "档案",
            "记录",
            "获得",
            "拿到",
            "使用",
            "需要",
            "统计",
            "被",
            "相关联",
            "我的",
            "我",
            "与",
            "因",
            "的",
            "了",
            "有",
            "是",
            "在",
            "过",
            "还",
            "吗",
            "年度",
            "，",
            ",",
            "？",
            "?",
        ] {
            text = text.replace(word, " ");
        }
    }
    if !kind.is_empty() {
        filters.push(format!("type:{kind}"));
    }
    if let Some(y) = year {
        filters.push(format!("year:{y:04}"));
    }
    filters.extend(text.split_whitespace().map(str::to_owned));
    Ok(Question {
        query: filters.join(" "),
        year,
        kind,
        topic,
        related,
        stage,
        missing,
    })
}

fn national_label(s: &str) -> bool {
    if contains(
        &s.to_ascii_lowercase(),
        &["非国家", "非全国", "非国奖", "不是国", "not national"],
    ) {
        return false;
    }
    contains(s, &["国奖", "国家级", "全国", "国家奖学金"]) || s.eq_ignore_ascii_case("national")
}

fn level(e: &Value) -> bool {
    matches!(
        e["field"].as_str(),
        Some("level" | "award_level" | "级别" | "奖项级别")
    ) && national_label(e["value"].as_str().unwrap_or(""))
}

fn keywords(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .filter(|s| {
            !matches!(
                s.split_once(':').map(|p| p.0),
                Some("year" | "tag" | "type" | "status")
            )
        })
        .map(str::to_ascii_lowercase)
        .collect()
}

fn text_citations(db: &Connection, id: &str, words: &[String]) -> Result<Vec<Value>> {
    let mut hits = Vec::new();
    if words.is_empty() {
        return Ok(hits);
    }
    for file in rows(
        db,
        "SELECT f.id,f.body,x.method,x.pdf_pages FROM files f JOIN record_files rf ON f.id=rf.file_id
         LEFT JOIN extractions x ON x.file_id=f.id
         WHERE rf.record_id=?1 AND f.extraction_state='indexed' ORDER BY f.id",
        [id],
    )? {
        let text = file["body"].as_str().unwrap_or("");
        let method = file["method"].as_str().unwrap_or("index");
        let paged = text.contains('\u{c}') || matches!(method, "pdf" | "ocr");
        let pdf_pages: HashSet<usize> = file["pdf_pages"].as_str().unwrap_or_default()
            .split(',')
            .filter_map(|p| p.trim().parse::<usize>().ok())
            .collect();
        for (page, body) in text.split('\u{c}').enumerate() {
            let origin = if method == "ocr" && pdf_pages.contains(&(page + 1)) {
                "pdf"
            } else {
                method
            };
            for (n, line) in body
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .enumerate()
            {
                let lowered = line.to_ascii_lowercase();
                if let Some(start) = words.iter().filter_map(|w| lowered.find(w)).min() {
                    let first = line[..start]
                        .char_indices()
                        .rev()
                        .nth(27)
                        .map_or(0, |(i, _)| i);
                    let excerpt: String = line[first..].chars().take(140).collect();
                    let locator = if paged {
                        format!("第 {} 页 第 {} 段", page + 1, n + 1)
                    } else {
                        format!("第 {} 段", n + 1)
                    };
                    hits.push(
                        json!({"record_id":id,"file_id":file["id"],"field":"text","value":excerpt,
                        "origin":origin,"review_state":"pending","locator":locator,
                        "page":paged.then_some(page+1),"paragraph":n+1}),
                    );
                    break;
                }
            }
        }
    }
    Ok(hits)
}

fn stage_matches(requested: &str, value: &str) -> bool {
    requested == value
        || matches!(
            (requested, value),
            ("paused", "搁置" | "暂停")
                | ("completed", "完成")
                | ("archived", "归档")
                | ("active", "活跃")
                | ("published", "发表")
                | ("submitted", "投稿")
                | ("review", "送审")
                | ("accepted", "接收")
        )
}

fn related_rows(anchor: &Value, neighbors: &Value, target: &str, verified: &mut Vec<Value>) {
    for row in neighbors.as_array().into_iter().flatten() {
        if row["kind"] != target && !(target == "platform" && journal::platform(row)) {
            continue;
        }
        let title = row["title"].as_str().unwrap_or_default();
        let subject = anchor["title"].as_str().unwrap_or_default();
        let relation = row["relation"].as_str().unwrap_or_default();
        let (from, to) = if row["direction"] == "in" {
            (title, subject)
        } else {
            (subject, title)
        };
        let citation = json!({"record_id":row["id"],"related_id":anchor["id"],"field":"关联",
            "value":format!("{from}  {relation}  {to}"),"origin":row["origin"],
            "review_state":"verified","locator":"已确认关联"});
        if let Some(existing) = verified.iter_mut().find(|r| r["id"] == row["id"]) {
            existing["citations"].as_array_mut().unwrap().push(citation);
            continue;
        }
        let mut item = row.clone();
        let mut citations = vec![citation];
        if row["summary"].as_str().is_some_and(|s| !s.is_empty()) {
            citations.push(record_citation(row, "summary", "档案摘要"));
        }
        item["citations"] = citations.into();
        item["neighbors"] = json!([anchor]);
        item["gaps"] = json!([]);
        verified.push(item);
    }
}

fn record_citation(item: &Value, field: &str, locator: &str) -> Value {
    json!({"record_id":item["id"],"field":field,"value":item[field],"origin":"record",
           "review_state":"pending","locator":locator})
}

fn selected_events(
    db: &Connection,
    item: &Value,
    question: &Question,
    proofs: &[Value],
) -> Result<Vec<Value>> {
    let events = rows(
        db,
        "SELECT id,kind,date_value,precision,source_id FROM events WHERE record_id=?1 ORDER BY date_value DESC",
        [item["id"].as_str().unwrap()],
    )?;
    let kind = item["kind"].as_str().unwrap();
    let mut matches = Vec::new();
    for event in &events {
        let stage = event["kind"].as_str().unwrap_or_default();
        if question.stage.is_some_and(|s| !stage_matches(s, stage)) {
            continue;
        }
        if kind == "award"
            && question.stage.is_none()
            && matches!(
                stage,
                "archived"
                    | "paused"
                    | "active"
                    | "completed"
                    | "incubating"
                    | "planned"
                    | "归档"
                    | "搁置"
                    | "活跃"
                    | "完成"
                    | "孵化"
                    | "立项"
            )
        {
            continue;
        }
        let date = journal::occurrence(kind, event, &events, proofs);
        if question.year.is_some_and(|y| date.year != y) {
            continue;
        }
        matches.push(json!({"id":event["id"],"kind":stage,"date_value":event["date_value"],"precision":event["precision"],
            "source_id":event["source_id"],"date_state":date.state}));
    }
    Ok(matches)
}

pub fn ask(db: &Connection, q: &str) -> Result<Value> {
    let question = scope(q)?;
    let range = question.year.map_or_else(
        || "全部事件日期（含未知）".to_owned(),
        |y| format!("{y:04}-01-01 至 {y:04}-12-31"),
    );
    let mut words = keywords(&question.query);
    if words.is_empty() && question.topic == "equipment" {
        words = keywords(if question.missing {
            "缺少 缺乏 设备不足 尚无"
        } else {
            "设备 仪器"
        });
    }
    let mut verified = Vec::new();
    let mut pending = Vec::new();
    let mut gaps = Vec::new();
    let Value::Array(items) = search(db, &question.query)? else {
        unreachable!()
    };
    for mut item in items {
        let id = item["id"].as_str().unwrap();
        let title = item["title"].as_str().unwrap();
        let Value::Array(mut citations) = get_evidence(db, id)? else {
            unreachable!()
        };
        let national = question.topic == "national";
        if national && !citations.iter().any(level) {
            let labels = rows(
                db,
                "SELECT tag AS label FROM tags WHERE record_id=?1
                UNION ALL SELECT alias FROM aliases WHERE record_id=?1",
                [id],
            )?;
            if !national_label(title)
                && !labels
                    .iter()
                    .any(|l| national_label(l["label"].as_str().unwrap_or_default()))
            {
                continue;
            }
        }
        let mut events = Vec::new();
        if question.year.is_some() || question.stage.is_some() {
            events = selected_events(db, &item, &question, &citations)?;
            if events.is_empty() {
                continue;
            }
        }
        let related = neighbors(db, id)?;
        if let Some(target) = question.related {
            related_rows(&item, &related, target, &mut verified);
            continue;
        }
        let project = related
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == "project")
            .filter_map(|r| r["title"].as_str())
            .collect::<Vec<_>>()
            .join("、");
        let subject = if project.is_empty() {
            title.to_owned()
        } else {
            format!("{title}（{project}）")
        };
        let mut missing = Vec::new();
        let equipment = question.topic == "equipment";
        if equipment {
            citations.retain(|e| journal::equipment_field(e["field"].as_str().unwrap_or_default()));
            if citations.is_empty() {
                missing.push(format!("{subject} 未登记设备证据"));
                if item["summary"].as_str().is_some_and(|s| !s.is_empty()) {
                    citations.push(record_citation(&item, "summary", "档案摘要"));
                }
            }
        }
        if citations.iter().any(|e| e["conflict"] == 1) {
            missing.push(format!("{subject} 的字段来源冲突，需复核"));
        }
        if item["kind"] == "award" {
            let has_source: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM record_files rf JOIN locations l ON l.file_id=rf.file_id
                 WHERE rf.record_id=?1 AND l.state='available')",
                [id], |r| r.get(0),
            )?;
            if !has_source {
                missing.push(format!("{subject} 缺少可访问的证明附件"));
            }
        }
        if !national {
            citations.extend(text_citations(db, id, &words)?);
        }
        let confirmed = citations.iter().any(|e| {
            if e["review_state"] != "verified" || e["conflict"] == 1 {
                return false;
            }
            if national {
                return level(e);
            }
            if equipment && question.missing {
                return matches!(
                    e["field"].as_str(),
                    Some("missing_equipment" | "缺少设备" | "设备缺口")
                ) || contains(
                    e["value"].as_str().unwrap_or_default(),
                    &["缺", "不足", "没有", "尚无", "不够", "欠缺"],
                );
            }
            let value = e["value"].as_str().unwrap_or_default().to_ascii_lowercase();
            equipment
                || words
                    .iter()
                    .all(|term| value.contains(term) || title.to_ascii_lowercase().contains(term))
        });
        if citations.is_empty() {
            citations.push(record_citation(&item, "title", "档案标题"));
            if missing.is_empty() {
                missing.push(format!("{subject} 未登记字段证据"));
            }
        }
        for event in &events {
            if event["source_id"].is_string()
                && citations.iter().any(|e| e["id"] == event["source_id"])
            {
                continue;
            }
            let date = event["date_value"].as_str().unwrap_or("日期未知");
            let stage = event["kind"].as_str().unwrap_or_default();
            citations.push(json!({"record_id":id,"event_id":event["id"],"field":"event",
                "value":format!("{date}  {stage}"),"locator":"档案事件","origin":"record","review_state":"pending"}));
        }
        gaps.extend(missing.iter().cloned());
        item["citations"] = Value::Array(citations);
        item["events"] = Value::Array(events);
        item["neighbors"] = related;
        item["gaps"] = Value::Array(missing.into_iter().map(Value::String).collect());
        if confirmed {
            verified.push(item);
        } else {
            pending.push(item);
        }
    }
    let unscanned = rows(
        db,
        "SELECT path,state FROM roots WHERE state<>'ready' ORDER BY path",
        [],
    )?;
    let unindexed: i64 = db.query_row(
        "SELECT count(*) FROM files WHERE extraction_state='unindexed'",
        [],
        |r| r.get(0),
    )?;
    let failed_paths = rows(
        db,
        "SELECT f.id,l.path FROM files f LEFT JOIN locations l ON f.id=l.file_id
                WHERE f.extraction_state='failed' ORDER BY l.path",
        [],
    )?;
    let message = if verified.is_empty() && pending.is_empty() {
        "在已索引范围内未找到".to_owned()
    } else {
        format!("已核实 {} 项，待核实 {} 项", verified.len(), pending.len())
    };
    Ok(
        json!({"scope":{"query":question.query,"year":question.year,"kind":question.kind,
        "topic":question.topic,"related":question.related,"stage":question.stage,"range":range,
        "unscanned":unscanned,"unindexed":unindexed,"failed":failed_paths.len(),"failed_paths":failed_paths},
        "verified":verified,"pending":pending,"gaps":gaps,"message":message}),
    )
}

// 私人清单仅输出受控字段，用清单内序号代替数据库 ID。
fn manifest(db: &Connection, q: &str, demo: bool) -> Result<Vec<Value>> {
    let (predicate, args) = filter(q)?;
    let sql=format!(
      "SELECT r.id,r.kind,r.title,r.status,
         (SELECT group_concat(DISTINCT date_value) FROM events e WHERE e.record_id=r.id) AS dates,
         (SELECT count(*) FROM evidence e WHERE e.record_id=r.id AND review_state='verified') AS verified,
         (SELECT count(*) FROM evidence e WHERE e.record_id=r.id AND review_state<>'verified') AS pending,
         (SELECT count(*) FROM record_files rf WHERE rf.record_id=r.id)
           +(SELECT count(*) FROM inventory_refs a WHERE a.record_id=r.id) AS attachments
       FROM records r WHERE {predicate} ORDER BY r.kind,r.title,r.id");
    let mut output = rows(db, &sql, params_from_iter(args))?;
    let mut index = HashMap::new();
    for (i, item) in output.iter_mut().enumerate() {
        let object = item.as_object_mut().unwrap();
        let id = object.remove("id").unwrap();
        index.insert(id.as_str().unwrap().to_owned(), i);
        if !demo
            || object["title"]
                .as_str()
                .is_some_and(|t| t.contains(['\\', '/', '@']) || t.chars().any(char::is_control))
        {
            object.remove("title");
        }
        if !matches!(
            item["kind"].as_str(),
            Some(
                "project"
                    | "award"
                    | "idea"
                    | "note"
                    | "experience"
                    | "experiment"
                    | "discovery"
                    | "file"
                    | "paper"
                    | "achievement"
                    | "study"
                    | "book"
                    | "reading"
                    | "plan"
                    | "map"
                    | "exhibit"
            )
        ) {
            item["kind"] = "other".into();
        }
        if !matches!(
            item["status"].as_str(),
            Some("incubating" | "planned" | "active" | "paused" | "completed" | "archived")
        ) {
            item["status"] = "unknown".into();
        }
        let dates: Vec<_> = item["dates"]
            .as_str()
            .unwrap_or_default()
            .split(',')
            .filter(|d| matches!(super::date_precision(d), Ok("day" | "year")))
            .collect();
        item["dates"] = json!(dates);
        item["ref"] = format!("R{:03}", i + 1).into();
        item["related"] = json!([]);
    }
    for link in rows(
        db,
        "SELECT from_id,to_id FROM links WHERE confirmed=1 ORDER BY from_id,to_id",
        [],
    )? {
        if let (Some(&from), Some(&to)) = (
            index.get(link["from_id"].as_str().unwrap()),
            index.get(link["to_id"].as_str().unwrap()),
        ) {
            let target = output[to]["ref"].clone();
            let list = output[from]["related"].as_array_mut().unwrap();
            if !list.contains(&target) {
                list.push(target);
            }
        }
    }
    Ok(output)
}

pub fn export(db: &Connection, q: &str, format: &str) -> Result<String> {
    let demo = crate::db::is_demo(db);
    let records = manifest(db, q, demo)?;
    let mode = if demo { "demo" } else { "personal" };
    match format {
        "json" => Ok(serde_json::to_string_pretty(
            &json!({"mode":mode,"records":records}),
        )?),
        "markdown" | "md" => {
            let label = if demo {
                "演示档案"
            } else {
                "个人档案清单"
            };
            let mut md = format!("# Olympus  {label}\n\n");
            for r in records {
                let label = r["title"].as_str().unwrap_or_default();
                let mut title = String::new();
                for c in label.chars() {
                    if c.is_ascii_punctuation() {
                        title.push('\\');
                    }
                    title.push(c);
                }
                let join = |key: &str| {
                    r[key]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("、")
                };
                let dates = join("dates");
                let related = join("related");
                writeln!(
                    md,
                    "## {} {}  {}\n",
                    r["ref"].as_str().unwrap(),
                    title,
                    r["kind"].as_str().unwrap()
                )?;
                writeln!(md, "- 状态 {}", r["status"].as_str().unwrap())?;
                writeln!(
                    md,
                    "- 事件日期 {}",
                    if dates.is_empty() { "未知" } else { &dates }
                )?;
                writeln!(
                    md,
                    "- 已核实证据 {} 条，待核实 {} 条，附件 {} 份",
                    r["verified"], r["pending"], r["attachments"]
                )?;
                if !related.is_empty() {
                    writeln!(md, "- 关联 {related}")?;
                }
                md.push('\n');
            }
            Ok(md)
        }
        _ => bail!("导出格式应为 json 或 markdown"),
    }
}
