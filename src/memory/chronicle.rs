use super::*;

pub fn timeline(db: &Connection, mode: usize, query: &str) -> Result<Vec<Value>> {
    let sql=match mode{
        1=>"SELECT id,kind,title,summary,id AS uid,date(created_at) AS date_value,'day' AS precision,
              'created' AS action,1 AS amount FROM records WHERE kind!='file'
          UNION ALL SELECT 'batch:'||date(created_at),'import','文件入库',NULL,'batch:'||date(created_at),
              date(created_at),'day','import',count(*) FROM records WHERE kind='file'
              GROUP BY date(created_at) ORDER BY date_value DESC,title,uid",
        2=>"SELECT a.object_id AS id,coalesce(r.kind,'missing') AS kind,a.label AS title,a.target AS summary,
              'log:'||a.seq AS uid,date(a.happened,'unixepoch','localtime') AS date_value,
              'day' AS precision,a.source AS action,a.happened AS touched,1 AS amount
             FROM activities a LEFT JOIN records r ON r.id=a.object_id WHERE a.undone=0 ORDER BY a.seq DESC",
        _=>"SELECT r.id,r.kind,r.title,coalesce(a.body,r.summary) AS summary,
            coalesce(e.id,'object:'||r.id) AS uid,e.date_value,coalesce(e.precision,'unknown') AS precision,
            coalesce(e.kind,r.kind) AS action,v.locator,v.file_id,v.review_state,1 AS amount
            FROM records r LEFT JOIN events e ON r.id=e.record_id
            LEFT JOIN evidence v ON e.source_id=v.id LEFT JOIN attempts a ON a.event_id=e.id
            WHERE r.kind!='file' OR e.id IS NOT NULL
            ORDER BY e.date_value IS NULL,e.date_value DESC,r.title,r.id,e.rowid DESC",
    };
    let mut list = rows(db, sql, [])?;
    if !query.is_empty() {
        let words = query.to_lowercase();
        list.retain(|x| {
            let text = format!(
                "{} {} {} {} {}",
                field(x, "title"),
                field(x, "summary"),
                field(x, "date_value"),
                field(x, "action"),
                field(x, "locator")
            )
            .to_lowercase();
            words.split_whitespace().all(|w| text.contains(w))
        });
    }
    Ok(list)
}

pub fn imports(db: &Connection, date: &str) -> Result<Vec<Value>> {
    rows(
        db,
        "SELECT id,title,kind FROM records WHERE kind='file' AND date(created_at)=?
        ORDER BY title COLLATE NOCASE,id",
        [date],
    )
}

pub fn annual(db: &Connection, year: &str) -> Result<Vec<Value>> {
    ensure!(
        year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()),
        "未标明年份"
    );
    rows(db,"WITH dated AS (
       SELECT DISTINCT record_id FROM events WHERE substr(date_value,1,4)=?1
    ), selected AS (
       SELECT r.id, CASE WHEN s.featured=1 THEN '代表作' WHEN w.id IS NOT NULL THEN '核实成果'
                  WHEN r.kind IN ('experiment','study','question','discovery','research') AND r.status NOT IN ('archived','completed')
                  THEN '未解问题' ELSE '事件' END AS section, r.title, r.kind, r.summary,
                  w.id IS NOT NULL AS official,
                  (SELECT e.date_value||'   '||a.body FROM attempts a JOIN events e ON a.event_id=e.id
                    WHERE a.question=r.id AND substr(e.date_value,1,4)=?1 ORDER BY a.rowid DESC LIMIT 1) AS attempt,
                  (SELECT group_concat(locator,'  ') FROM (SELECT DISTINCT c.locator FROM attempts a
                    JOIN events e ON a.event_id=e.id JOIN revisit_clues c ON a.clue=c.id
                    WHERE a.question=r.id AND substr(e.date_value,1,4)=?1)) AS trace,
                  (SELECT group_concat(value,'  ') FROM (SELECT DISTINCT e.value FROM certified_facts e WHERE e.record_id=r.id
                    AND e.field IN ('year','grade','level','stage','result','contribution','role'))) AS facts,
                  (SELECT group_concat(locator,'  ') FROM (SELECT DISTINCT e.locator FROM evidence e WHERE e.record_id=r.id
                    AND e.locator IS NOT NULL)) AS locator
             FROM dated d JOIN records r ON d.record_id=r.id
             LEFT JOIN certified_works w ON w.id=r.id LEFT JOIN showcase s ON s.record_id=r.id
       )
       SELECT * FROM selected ORDER BY CASE section WHEN '代表作' THEN 0 WHEN '核实成果' THEN 1 WHEN '未解问题' THEN 2 ELSE 3 END,title,id",[year])
}
