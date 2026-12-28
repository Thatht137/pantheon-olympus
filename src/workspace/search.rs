use super::*;
use rusqlite::params_from_iter;

pub fn condition(token: &str) -> bool {
    let Some((k, v)) = token.split_once(':') else {
        return false;
    };
    match k {
        "year" => v.len() == 4 && v.bytes().all(|c| c.is_ascii_digit()),
        "type" | "tag" | "status" | "project" => !v.is_empty(),
        _ => false,
    }
}

pub fn without_filter(query: &str, skip: Option<usize>) -> String {
    query
        .split_whitespace()
        .enumerate()
        .filter_map(|(i, t)| (!(condition(t) && skip.is_none_or(|n| n == i))).then_some(t))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn unindexed(db: &Connection) -> Result<(usize, usize)> {
    let files: usize = db.query_row(
        "SELECT count(*) FROM files WHERE extraction_state!='indexed'",
        [],
        |r| r.get(0),
    )?;
    let names: usize = db.query_row(
        "SELECT coalesce(sum(files),0) FROM inventory_sources",
        [],
        |r| r.get(0),
    )?;
    Ok((files, names))
}

pub fn find(db: &Connection, q: &str, files_only: bool) -> Result<Vec<Value>> {
    let q = q.trim();
    ensure!(
        !q.is_empty() && q.chars().count() <= 200,
        "请填写 1 到 200 字"
    );
    if files_only {
        let words = q.split_whitespace().collect::<Vec<_>>();
        let clauses = words
            .iter()
            .map(|_| "instr(lower(l.path),lower(?))>0")
            .collect::<Vec<_>>()
            .join(" AND ");
        let mut out = rows(
            db,
            &format!(
                "SELECT l.path,l.file_id,f.id,r.title,'file' AS kind,l.state,'原件路径' AS reason
            FROM locations l JOIN files f ON l.file_id=f.id JOIN records r ON f.id=r.id
            WHERE {clauses} AND l.state!='changed' ORDER BY l.path COLLATE NOCASE,l.path LIMIT 300"
            ),
            params_from_iter(words),
        )?;
        for r in &mut out {
            let name = r["path"]
                .as_str()
                .and_then(|p| Path::new(p).file_name())
                .and_then(|p| p.to_str())
                .unwrap_or_default()
                .to_owned();
            r["title"] = json!(name);
        }
        if !db::is_demo(db) {
            let page = files::inventory::first_matches(db, q, 300)?;
            let seen = out
                .iter()
                .map(|r| r["path"].clone())
                .collect::<std::collections::HashSet<_>>();
            for mut file in page {
                if seen.contains(&file["path"]) {
                    continue;
                }
                file["item_id"] = file["id"].clone();
                file["id"] = json!(format!("item:{}", file["id"]));
                file["kind"] = json!("file");
                file["reason"] = json!("路径");
                out.push(file);
            }
        }
        return Ok(out);
    }
    let mut args = Vec::new();
    let mut tests = Vec::new();
    let mut first = None;
    for word in q.split_whitespace() {
        let (key, v) = word.split_once(':').unwrap_or(("", word));
        let param = format!("?{}", args.len() + 1);
        let val = v.to_ascii_lowercase();
        let condition = match key {
            "type" | "status" if !v.is_empty() => {
                let column = if key == "type" { "kind" } else { "status" };
                args.push(val);
                format!("r.{column}={param} COLLATE NOCASE")
            }
            "year" if v.len() == 4 && v.bytes().all(|b| b.is_ascii_digit()) => {
                args.push(val);
                format!(
                    "r.id IN (SELECT record_id FROM events WHERE substr(date_value,1,4)={param})"
                )
            }
            "project" if !v.is_empty() => {
                args.push(val);
                format!("r.id IN (SELECT id FROM records WHERE kind='project' AND instr(lower(title),{param})
                    UNION ALL SELECT a.from_id FROM links a JOIN records p ON a.to_id=p.id
                      WHERE a.confirmed=1 AND p.kind='project' AND instr(lower(p.title),{param})
                    UNION ALL SELECT a.to_id FROM links a JOIN records p ON a.from_id=p.id
                      WHERE a.confirmed=1 AND p.kind='project' AND instr(lower(p.title),{param})
                    UNION ALL SELECT c.record_id FROM captures c JOIN records p ON c.source_id=p.id
                      WHERE p.kind='project' AND instr(lower(p.title),{param}))")
            }
            "tag" if !v.is_empty() => {
                args.push(val);
                format!("r.id IN (SELECT record_id FROM tags WHERE lower(tag)={param})")
            }
            _ => {
                let mut text = word.to_ascii_lowercase();
                let plain_year = text.len() == 4 && text.bytes().all(|b| b.is_ascii_digit());
                if !plain_year {
                    text = db
                        .query_row("SELECT synonym FROM keywords WHERE word=?", [&text], |r| {
                            r.get(0)
                        })
                        .optional()?
                        .unwrap_or_else(|| {
                            if text == "国奖" {
                                "国家级".into()
                            } else {
                                text.clone()
                            }
                        })
                        .to_ascii_lowercase();
                }
                let alternate = text != word.to_ascii_lowercase();
                args.push(text);
                if first.is_none() && !plain_year {
                    first = Some(param.clone())
                }
                let date = if plain_year {
                    format!(" UNION ALL SELECT record_id FROM events WHERE substr(date_value,1,4)={param}")
                } else {
                    String::new()
                };
                let matching = |p: &str| {
                    let param = p;
                    format!("r.id IN (
                    SELECT id FROM records WHERE instr(lower(title),{param}) OR instr(lower(summary),{param})
                         OR (number IS NOT NULL AND (printf('%02d',number)={param} OR cast(number AS TEXT)={param}))
                    UNION ALL SELECT record_id FROM aliases WHERE instr(lower(alias),{param})
                    UNION ALL SELECT record_id FROM tags WHERE instr(lower(tag),{param})
                    UNION ALL SELECT question FROM attempts WHERE instr(lower(body),{param})
                    UNION ALL SELECT record_id FROM questions WHERE instr(lower(blocker||' '||required||' '||next_step),{param})
                    UNION ALL SELECT record_id FROM inventory_refs WHERE instr(lower(title),{param})
                    UNION ALL SELECT record_id FROM project_paths WHERE instr(lower(path),{param})
                    UNION ALL SELECT record_id FROM evidence WHERE instr(lower(value),{param}) OR instr(lower(locator),{param})
                    UNION ALL SELECT a.record_id FROM locations l JOIN record_files a ON a.file_id=l.file_id
                              WHERE l.state!='changed' AND instr(lower(l.path),{param})
                    UNION ALL SELECT a.record_id FROM files f JOIN record_files a ON a.file_id=f.id WHERE f.extraction_state='indexed' AND instr(lower(f.body),{param})
                    AND EXISTS(SELECT 1 FROM locations l WHERE l.file_id=f.id AND l.state='available')
                    {date})")
                };
                if alternate {
                    let raw = format!("?{}", args.len() + 1);
                    args.push(word.to_ascii_lowercase());
                    format!("({} OR {})", matching(&param), matching(&raw))
                } else {
                    matching(&param)
                }
            }
        };
        tests.push(condition);
    }
    let p = first.unwrap_or_else(|| "NULL".to_owned());
    let query=format!("SELECT r.id,r.kind,r.title,r.status,r.number,r.summary,
          CASE WHEN r.kind='award' THEN (SELECT group_concat(y,' / ') FROM (
              SELECT DISTINCT substr(e.date_value,1,4) AS y FROM events e
              WHERE e.record_id=r.id AND e.kind='award' AND e.date_value IS NOT NULL ORDER BY y DESC
          )) END AS event_year,
          coalesce((SELECT count(*) FROM inventory_refs a WHERE a.record_id=r.id),0) AS originals,
          CASE WHEN r.number IS NOT NULL AND (printf('%02d',r.number)={p} OR cast(r.number AS TEXT)={p}) THEN 0
          WHEN lower(r.title)={p} THEN 1
          WHEN EXISTS(SELECT 1 FROM aliases a WHERE a.record_id=r.id AND instr(lower(a.alias),{p})) THEN 2
          WHEN instr(lower(r.title),{p}) THEN 3
          WHEN EXISTS(SELECT 1 FROM inventory_refs a WHERE a.record_id=r.id AND instr(lower(a.title),{p}))
            OR EXISTS(SELECT 1 FROM locations l JOIN record_files a ON a.file_id=l.file_id
                 WHERE a.record_id=r.id AND l.state!='changed' AND instr(lower(l.path),{p})) THEN 4
          WHEN EXISTS(SELECT 1 FROM evidence e WHERE r.id=e.record_id AND
                  (instr(lower(e.value),{p}) OR instr(lower(e.locator),{p}))) THEN 5
          WHEN EXISTS(SELECT 1 FROM tags t WHERE t.record_id=r.id AND instr(lower(t.tag),{p})) THEN 6
          WHEN instr(lower(r.summary),{p}) OR EXISTS(SELECT 1 FROM attempts a WHERE a.question=r.id AND instr(lower(a.body),{p})) THEN 7
          WHEN {p} IS NULL THEN 9 ELSE 8 END AS score,
          (SELECT e.value||'  '||coalesce(e.locator,'') FROM evidence e WHERE e.record_id=r.id AND
              (instr(lower(e.value),{p}) OR instr(lower(e.locator),{p})) ORDER BY e.review_state='verified' DESC LIMIT 1) AS evidence_hit,
          coalesce((SELECT substr(t.body,max(1,instr(lower(t.body),{p})-20),90) FROM attempts t
            WHERE t.question=r.id AND instr(lower(t.body),{p}) ORDER BY t.rowid DESC LIMIT 1),
           (SELECT substr(f.body,max(1,instr(lower(f.body),{p})-20),90) FROM files f
               JOIN record_files a ON f.id=a.file_id WHERE a.record_id=r.id AND f.extraction_state='indexed' AND instr(lower(f.body),{p})
               AND EXISTS(SELECT 1 FROM locations l WHERE l.file_id=f.id AND l.state='available') LIMIT 1)) AS snippet
          FROM records r WHERE {}
          ORDER BY score,(SELECT count(*) FROM evidence e WHERE e.record_id=r.id AND e.review_state='verified') DESC,
          (SELECT max(touched) FROM work_context c WHERE c.object_id=r.id) DESC,r.id LIMIT 300",tests.join(" AND "));
    let mut results = rows(db, &query, params_from_iter(args))?;
    for r in &mut results {
        let score = r["score"].as_u64().unwrap_or(9) as usize;
        r["reason"] = json!(
            [
                "编号",
                "标题",
                "别名",
                "标题",
                "文件名",
                "字段",
                "标签",
                "摘要",
                "正文或路径",
                "筛选"
            ][score]
        );
    }
    for mut group in catalog::drafts::groups(db, q)? {
        group["reason"] = json!("材料组");
        results.push(group);
    }
    results.extend(crate::materials::matches(db, q)?);
    if results.is_empty() && !db::is_demo(db) && !q.contains(':') {
        return find(db, q, true);
    }
    Ok(results)
}
