use crate::catalog;
use anyhow::{ensure, Result};
use chrono::{Datelike, Local, NaiveDate, SecondsFormat};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

fn list<'a>(row: &'a Value, key: &str) -> &'a [Value] {
    row[key].as_array().map_or(&[], Vec::as_slice)
}

fn refreshed() -> String {
    Local::now().to_rfc3339_opts(SecondsFormat::Secs, false)
}

pub(crate) fn equipment_field(field: &str) -> bool {
    matches!(
        field,
        "equipment"
            | "missing_equipment"
            | "instrument"
            | "device"
            | "设备"
            | "仪器"
            | "缺少设备"
            | "所需设备"
            | "设备缺口"
    )
}

pub(crate) fn platform(link: &Value) -> bool {
    if !matches!(text(link, "status"), "active" | "completed") {
        return false;
    }
    match text(link, "kind") {
        "platform" | "equipment" => true,
        "project" | "experiment" => ["relation", "title", "summary"].iter().any(|key| {
            let label = text(link, key).to_ascii_lowercase();
            [
                "平台",
                "设备",
                "实验台",
                "仪器",
                "装置",
                "platform",
                "equipment",
            ]
            .iter()
            .any(|s| label.contains(s))
        }),
        _ => false,
    }
}

fn revisit_row(r: &Value) -> Value {
    let related = list(r, "neighbors");
    let ideas: Vec<_> = related.iter().filter(|n| n["kind"] == "idea").collect();
    let platforms: Vec<_> = related.iter().filter(|n| platform(n)).collect();
    let mut detail = Vec::new();
    let mut gaps = Vec::new();
    let mut equipment = Vec::new();
    let mut observations = Vec::new();
    let mut reasons = Vec::new();
    let paused = r["status"] == "paused";
    let description = text(r, "summary");
    if r["kind"] == "idea" {
        detail.push(format!("原始想法  {}", text(r, "title")));
    }
    for idea in &ideas {
        detail.push(format!("原始想法  {}", text(idea, "title")));
        if !text(idea, "summary").is_empty() {
            detail.push(text(idea, "summary").to_owned());
        }
    }
    if !description.is_empty() {
        detail.push(format!("档案摘要  {description}"));
    }
    for event in list(r, "events").iter().filter(|e| e["kind"] == "paused") {
        detail.push(format!(
            "搁置事件  {}",
            event["date_value"].as_str().unwrap_or("日期未知")
        ));
    }
    for e in list(r, "evidence") {
        let field = text(e, "field");
        let label = if equipment_field(field) {
            equipment.push(e);
            "设备"
        } else if matches!(
            field,
            "observation" | "failure" | "result" | "观测" | "观察" | "失败记录" | "结果"
        ) {
            observations.push(e);
            "观测"
        } else if matches!(
            field,
            "reason" | "obstacle" | "blocker" | "pause_reason" | "原因" | "搁置原因" | "限制"
        ) {
            reasons.push(e);
            "限制"
        } else {
            continue;
        };
        let review = if e["conflict"] == 1 {
            "有冲突"
        } else if e["review_state"] == "verified" {
            "已核实"
        } else {
            "待复核"
        };
        detail.push(format!("{label}  {}  {review}", text(e, "value")));
        let locator = text(e, "locator");
        if !locator.is_empty() {
            detail.push(format!("出处  {locator}"));
        }
    }
    if paused && reasons.is_empty() && equipment.is_empty() && description.is_empty() {
        gaps.push("未记录搁置原因");
    }
    if paused && r["kind"] == "experiment" && observations.is_empty() {
        gaps.push("未登记实验观测");
    }
    if !equipment.is_empty() && platforms.is_empty() {
        gaps.push("未关联可复查的设备或实验平台");
    }
    if list(r, "evidence")
        .iter()
        .any(|e| e["conflict"] == 1 || e["review_state"] == "stale")
    {
        gaps.push("原始证据有冲突或版本变化");
    }
    for p in &platforms {
        detail.push(format!("候选平台  {}", text(p, "title")));
        detail.push(format!("已确认关联  {}", text(p, "relation")));
        if !text(p, "summary").is_empty() {
            detail.push(text(p, "summary").to_owned());
        }
    }
    for linked in related
        .iter()
        .filter(|n| n["kind"] != "idea" && !platform(n))
    {
        detail.push(format!(
            "{}  {}",
            text(linked, "relation"),
            text(linked, "title")
        ));
    }
    let suggestion = if !platforms.is_empty() {
        "对照原始限制核验平台规格和可用性，再决定是否复试"
    } else if !equipment.is_empty() {
        "按原始设备要求寻找可用平台，核实后再关联"
    } else if paused {
        "回看搁置原因，核对哪些限制仍然存在"
    } else {
        "补充可检验的假设，关联实验或观测"
    };
    for gap in &gaps {
        detail.push(format!("缺口  {gap}"));
    }
    detail.push(format!("建议  {suggestion}"));
    let summary = if !platforms.is_empty() {
        "平台待核验"
    } else if !equipment.is_empty() {
        "设备待核对"
    } else if paused {
        "搁置待复查"
    } else {
        "灵感待重访"
    };
    json!({"id":r["id"],"kind":r["kind"],"title":r["title"],"summary":summary,"detail":detail,
           "status":r["status"],"record_summary":description,"record_updated_at":r["updated_at"],
           "ideas":ideas,"platforms":platforms,"equipment":equipment,"observations":observations,
           "reasons":reasons,"evidence":r["evidence"],"events":r["events"],"gaps":gaps,"suggestion":suggestion})
}

fn matches(db: &Connection, q: &str) -> Result<HashSet<String>> {
    if q.is_empty() {
        return Ok(HashSet::new());
    }
    Ok(catalog::search(db, q)?
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| text(r, "id").to_owned())
        .collect())
}

pub fn revisit(db: &Connection, query: &str) -> Result<Value> {
    let (filters, words): (Vec<_>, Vec<_>) = query.split_whitespace().partition(|s| {
        matches!(
            s.split_once(':').map(|p| p.0),
            Some("year" | "status" | "type" | "tag")
        )
    });
    let eligible = matches(db, &filters.join(" "))?;
    let hits = matches(db, &words.join(" "))?;
    let mut statement = db.prepare(
        "SELECT id FROM records WHERE
        (kind IN ('experiment','project') AND status='paused') OR
        (kind='idea' AND status IN ('incubating','planned','active','paused'))
        ORDER BY status='paused' DESC,kind='experiment' DESC,title,id",
    )?;
    let mut rows = Vec::new();
    let mut included = HashSet::new();
    for id in statement.query_map([], |r| r.get::<_, String>(0))? {
        let id = id?;
        if included.contains(&id) || (!filters.is_empty() && !eligible.contains(&id)) {
            continue;
        }
        let r = catalog::get_record(db, &id)?;
        let linked = list(&r, "neighbors");
        if !words.is_empty()
            && !hits.contains(&id)
            && !linked.iter().any(|n| hits.contains(text(n, "id")))
        {
            continue;
        }
        if r["kind"] != "idea" {
            included.extend(
                linked
                    .iter()
                    .filter(|n| n["kind"] == "idea")
                    .map(|n| text(n, "id").to_owned()),
            );
        }
        rows.push(revisit_row(&r));
    }
    Ok(
        json!({"source":"当前工作区的灵感、搁置档案、证据与已确认关联",
        "updated_at":refreshed(),"query":query,"rows":rows}),
    )
}

fn date_year(s: &str) -> Option<i32> {
    let year = if s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse().ok()?
    } else if s.len() == 10 {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?.year()
    } else {
        return None;
    };
    (1..=9999).contains(&year).then_some(year)
}

pub(crate) struct Occurrence {
    pub year: i32,
    pub state: &'static str,
    sources: Vec<Value>,
}

// 年度归属只取事件日期。证据可以否定日期，不能替未知事件补日期。
pub(crate) fn occurrence(
    kind: &str,
    event: &Value,
    events: &[Value],
    evidence: &[Value],
) -> Occurrence {
    let dated = matches!(text(event, "precision"), "year" | "day");
    let date = text(event, "date_value");
    let recorded = dated.then(|| date_year(date)).flatten();
    let award = kind == "award" && matches!(text(event, "kind"), "award" | "awarded" | "获奖");
    let single = events.len() <= 1;
    let mut conflict = false;
    let mut stale = false;
    let mut years = HashSet::new();
    let mut sources = Vec::new();
    if let Some(year) = recorded {
        years.insert(year);
    }
    if award {
        for e in events
            .iter()
            .filter(|e| matches!(text(e, "kind"), "award" | "awarded" | "获奖"))
        {
            if e["precision"] != "unknown" {
                years.extend(date_year(text(e, "date_value")));
            }
        }
    }
    for e in evidence {
        let referenced = event["source_id"].is_string() && e["id"] == event["source_id"];
        let date_field = matches!(
            text(e, "field"),
            "year"
                | "date"
                | "award_year"
                | "award_date"
                | "年份"
                | "日期"
                | "发生日期"
                | "获奖年份"
                | "获奖日期"
        );
        if !(referenced || date_field && (award || single)) {
            continue;
        }
        if date_field {
            let value = text(e, "value").trim_end_matches('年');
            years.extend(date_year(value));
            conflict |= e["conflict"] == 1;
            if date.len() == 10 && value.len() == 10 && date_year(value).is_some() {
                conflict |= value != date;
            }
        }
        stale |= e["review_state"] == "stale";
        sources.push(e.clone());
    }
    let state = if conflict || years.len() > 1 {
        "conflict"
    } else if stale {
        "stale"
    } else if recorded.is_none() {
        "unknown"
    } else {
        "dated"
    };
    Occurrence {
        year: if state == "dated" {
            recorded.unwrap_or(0)
        } else {
            0
        },
        state,
        sources,
    }
}

fn event_name(s: &str) -> &str {
    match s {
        "award" | "awarded" => "获奖",
        "idea" => "灵感",
        "incubating" => "孵化",
        "planned" => "立项",
        "active" => "活跃",
        "paused" => "搁置",
        "completed" => "完成",
        "archived" => "归档",
        "submitted" => "投稿",
        "review" => "送审",
        "accepted" => "接收",
        "published" => "发表",
        "" => "未登记事件",
        other => other,
    }
}

#[derive(Default)]
struct Group {
    events: usize,
    records: HashSet<String>,
    by_kind: BTreeMap<String, usize>,
}

pub fn yearbook(db: &Connection, year: Option<i32>) -> Result<Value> {
    ensure!(
        year.is_none_or(|y| (0..=9999).contains(&y)),
        "请选择四位年份或用 0 查看未知日期"
    );
    let mut statement = db.prepare(
        "SELECT r.id FROM records r WHERE r.kind<>'file'
         OR EXISTS(SELECT 1 FROM events e WHERE e.record_id=r.id) ORDER BY r.title,r.id",
    )?;
    let mut totals: BTreeMap<i32, Group> = BTreeMap::new();
    let mut rows = Vec::new();
    let mut conflicts = HashSet::new();
    for id in statement.query_map([], |r| r.get::<_, String>(0))? {
        let id = id?;
        let r = catalog::get_record(db, &id)?;
        let events = list(&r, "events");
        let undated = Value::Null;
        let entries = if events.is_empty() {
            std::slice::from_ref(&undated)
        } else {
            events
        };
        let kind = text(&r, "kind");
        for event in entries {
            let checked = occurrence(kind, event, events, list(&r, "evidence"));
            let bucket = checked.year;
            let group = totals.entry(bucket).or_default();
            if !event.is_null() {
                group.events += 1;
            }
            if group.records.insert(id.clone()) {
                *group.by_kind.entry(kind.to_owned()).or_default() += 1;
            }
            if checked.state == "conflict" {
                conflicts.insert(id.clone());
            }
            if year.is_some_and(|y| y != bucket) {
                continue;
            }
            let action = event_name(text(event, "kind"));
            let label = match checked.state {
                "conflict" => "日期冲突",
                "stale" => "日期待复核",
                "unknown" => "日期未知",
                _ => text(event, "date_value"),
            };
            let mut detail = vec![format!("事件  {action}"), format!("时间  {label}")];
            if bucket == 0 && event["date_value"].is_string() {
                detail.push(format!("原登记日期  {}", text(event, "date_value")));
            }
            if !text(&r, "summary").is_empty() {
                detail.push(text(&r, "summary").to_owned());
            }
            if checked.sources.is_empty() {
                detail.push(if event.is_null() {
                    "来源  档案登记".to_owned()
                } else {
                    "来源  库内事件".to_owned()
                });
            }
            for e in &checked.sources {
                let review = if e["review_state"] == "verified" {
                    "已核实"
                } else {
                    "待复核"
                };
                detail.push(format!("证据  {}  {review}", text(e, "value")));
                if !text(e, "locator").is_empty() {
                    detail.push(format!("出处  {}", text(e, "locator")));
                }
            }
            rows.push(json!({"id":id,"title":r["title"],"kind":kind,"summary":format!("{label} {action}"),
                "year":bucket,"detail":detail,"event_id":event["id"],"event_kind":event["kind"],
                "date_state":checked.state,"date_value":event["date_value"],"precision":event["precision"],
                "source_id":event["source_id"],"citations":checked.sources,"record_updated_at":r["updated_at"]}));
        }
    }
    rows.sort_by(|a, b| {
        b["year"]
            .as_i64()
            .cmp(&a["year"].as_i64())
            .then_with(|| text(b, "date_value").cmp(text(a, "date_value")))
    });
    let years: Vec<_> = totals.keys().rev().copied().collect();
    let unknown = totals.get(&0).map_or(0, |g| g.records.len());
    let groups: Vec<_> = totals.into_iter().rev().map(|(y, g)| {
        let label = if y == 0 {"日期未知".to_owned()} else {format!("{y:04} 年")};
        json!({"year":y,"label":label,"events":g.events,"records":g.records.len(),"by_kind":g.by_kind})
    }).collect();
    Ok(
        json!({"source":"当前工作区的事件日期与字段证据","updated_at":refreshed(),
        "year":year,"years":years,"groups":groups,"unknown_count":unknown,"conflict_count":conflicts.len(),"rows":rows}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Result<Connection> {
        let db = Connection::open_in_memory()?;
        crate::db::migrate(&db)?;
        db.execute_batch(
            "INSERT INTO records(id,kind,title,summary,status) VALUES
                ('i','idea','回波分离','提高采样带宽','incubating'),
                ('x','experiment','双峰实验','缺少高速示波器','paused'),
                ('p','project','新光学台','设备参数待核对','active'),
                ('hidden','project','未经确认的候选平台','','active');
             INSERT INTO evidence(id,record_id,field,value,locator,review_state) VALUES
                ('o','x','observation','双峰重叠','第 1 段','verified'),
                ('d','x','equipment','缺少高速示波器','第 2 段','verified');
             INSERT INTO links(from_id,relation,to_id,confirmed) VALUES
                ('i','启发','x',1),('x','复查设备','p',1),('x','可用平台','hidden',0);
             INSERT INTO events(id,record_id,kind,date_value,precision) VALUES
                ('e1','i','idea','2021','year'),('e2','x','paused','2022','year'),
                ('e3','p','active','2026-03-01','day'),('e4','p','completed','2026-12-01','day');",
        )?;
        Ok(db)
    }

    #[test]
    fn revisit_matches_sources_without_promoting_links() -> Result<()> {
        let db = setup()?;
        db.pragma_update(None, "query_only", true)?;
        for q in ["示波器", "回波分离", "新光学台", "status:paused 示波器"] {
            let result = revisit(&db, q)?;
            let row = &result["rows"][0];
            assert_eq!(row["id"], "x");
            assert_eq!(row["ideas"][0]["id"], "i");
            assert_eq!(row["platforms"][0]["id"], "p");
            assert_eq!(row["observations"][0]["locator"], "第 1 段");
            assert_eq!(row["equipment"][0]["id"], "d");
            assert!(!row["suggestion"].as_str().unwrap().is_empty());
            assert!(!row.to_string().contains("未经确认"));
        }
        assert_eq!(revisit(&db, "未经确认")?["rows"], json!([]));
        assert_eq!(catalog::get_record(&db, "x")?["status"], "paused");
        Ok(())
    }

    #[test]
    fn yearbook_preserves_events_and_deduplicates_records() -> Result<()> {
        let db = setup()?;
        db.pragma_update(None, "query_only", true)?;
        let all = yearbook(&db, None)?;
        assert_eq!(all["years"], json!([2026, 2022, 2021, 0]));
        assert_eq!(all["groups"][0]["events"], 2);
        assert_eq!(all["groups"][0]["records"], 1);
        assert_eq!(all["groups"][0]["by_kind"]["project"], 1);
        assert_eq!(all["rows"][0]["date_value"], "2026-12-01");
        assert_eq!(all["unknown_count"], 1);
        assert_eq!(yearbook(&db, Some(2022))?["rows"][0]["id"], "x");
        assert_eq!(yearbook(&db, Some(0))?["rows"][0]["id"], "hidden");
        assert!(yearbook(&db, Some(10000)).is_err());
        for row in all["rows"].as_array().unwrap() {
            let record = catalog::get_record(&db, row["id"].as_str().unwrap())?;
            assert_eq!(record["title"], row["title"]);
        }
        Ok(())
    }

    #[test]
    fn contradictory_or_missing_dates_stay_out_of_dated_groups() -> Result<()> {
        let db = setup()?;
        db.execute_batch(
            "INSERT INTO records(id,kind,title) VALUES ('a','award','测量竞赛'),('b','file','2025.txt');
             INSERT INTO evidence(id,record_id,field,value,review_state) VALUES
                ('y','a','year','2025','verified'),('r','a','year','2024','pending');
             INSERT INTO events(id,record_id,kind,date_value,precision,source_id)
                VALUES ('e5','a','award','2025','year','y'),('e6','a','award','2024','year','r');
             UPDATE records SET updated_at='2025-04-01' WHERE id='hidden';")?;
        assert_eq!(yearbook(&db, Some(2025))?["rows"], json!([]));
        assert_eq!(yearbook(&db, Some(2024))?["rows"], json!([]));
        let unknown = yearbook(&db, Some(0))?;
        assert_eq!(unknown["conflict_count"], 1);
        assert_eq!(unknown["unknown_count"], 2);
        let award = unknown["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "a")
            .unwrap();
        assert_eq!(award["date_state"], "conflict");
        assert_eq!(award["citations"].as_array().unwrap().len(), 2);
        Ok(())
    }
}
