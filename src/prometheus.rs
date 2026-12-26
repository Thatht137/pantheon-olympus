use anyhow::{anyhow, ensure, Context, Result};
use chrono::{DateTime, Utc};
use rusqlite::{config::DbConfig, Connection, DatabaseName, OpenFlags, OptionalExtension, Row};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs::{self, File},
    io::Read,
    path::{Component, Path},
    time::SystemTime,
};

#[cfg(test)]
mod tests;

pub fn browse(db: &Connection, path: Option<&Path>, query: &str) -> Result<Value> {
    let mode: String = db.query_row("SELECT value FROM settings WHERE key='mode'", [], |r| {
        r.get(0)
    })?;
    let filter = Filter::parse(query)?;
    if mode == "demo" {
        let sample = Connection::open_in_memory()?;
        seed(&sample)?;
        return Ok(json!({
            "source":"Prometheus 演示",
            "updated_at":"2026-12-01T00:00:00Z",
            "timestamp_basis":"demo",
            "rows":read(&sample,&filter)?
        }));
    }
    ensure!(mode == "local", "无法确认工作区模式");
    let path = path.context("请选择 Prometheus 静态快照")?;
    let uri = snapshot_uri(path)?;
    let before = snapshot_stamp(path)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_PRIVATE_CACHE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let source = Connection::open_with_flags(uri, flags)
        .map_err(|_| anyhow!("无法只读打开 Prometheus 静态快照"))?;
    ensure!(
        source.is_readonly(DatabaseName::Main)?,
        "快照未以只读模式打开"
    );
    let rows =
        read(&source, &filter).map_err(|_| anyhow!("Prometheus 快照的表结构或数据不兼容"))?;
    drop(source);
    ensure!(snapshot_stamp(path)? == before, "读取期间快照已变化");
    Ok(json!({
        "source":"Prometheus 静态快照",
        "updated_at":DateTime::<Utc>::from(before.1).to_rfc3339(),
        "timestamp_basis":"snapshot_mtime",
        "rows":rows
    }))
}

fn snapshot_uri(path: &Path) -> Result<String> {
    ensure!(
        path.is_absolute() && !path.components().any(|p| p == Component::ParentDir),
        "请使用快照的本地绝对路径"
    );
    let name = path.to_str().context("快照路径需要 UTF-8")?;
    #[cfg(windows)]
    let name = {
        use std::path::Prefix;
        ensure!(
            matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))),
            "请使用本地盘符路径"
        );
        let name = name.strip_prefix(r"\\?\").unwrap_or(name);
        ensure!(!name[2..].contains(':'), "不支持备用数据流");
        format!("/{}", name.replace('\\', "/"))
    };
    ensure!(!name.starts_with("//"), "只支持本地快照");
    let mut uri = String::from("file:");
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            uri.push(b as char);
        } else {
            write!(uri, "%{b:02X}")?;
        }
    }
    uri.push_str("?mode=ro&immutable=1");
    Ok(uri)
}

fn snapshot_stamp(path: &Path) -> Result<(u64, SystemTime)> {
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = fs::symlink_metadata(part)?;
        ensure!(!meta.is_symlink(), "快照路径不允许链接");
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                "快照路径不允许重解析点"
            );
        }
    }
    // immutable 不回放日志，拒绝存在未合并事务风险的副本。
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        match fs::symlink_metadata(sidecar) {
            Ok(_) => anyhow::bail!("快照旁存在事务文件，请使用独立的静态副本"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    let meta = fs::metadata(path)?;
    ensure!(meta.is_file(), "快照必须是普通文件");
    let mut header = [0; 20];
    File::open(path)?.read_exact(&mut header)?;
    ensure!(&header[..16] == b"SQLite format 3\0", "请选择 SQLite 快照");
    ensure!(header[18..] == [1, 1], "需要非 WAL 模式的静态快照");
    Ok((meta.len(), meta.modified()?))
}

fn table(db: &Connection, name: &str) -> Result<bool> {
    let physical: Option<bool> = db.query_row(
        "SELECT type='table' AND rootpage>0 FROM main.sqlite_schema WHERE name=?1 COLLATE NOCASE",
        [name], |r| r.get(0)
    ).optional()?;
    let Some(physical) = physical else {
        return Ok(false);
    };
    ensure!(physical, "仅允许普通表");
    // 表名来自固定清单，禁止从生成列间接取出私人字段。
    let mut stmt = db.prepare(&format!("PRAGMA main.table_xinfo({name})"))?;
    let columns = stmt.query_map([], |r| r.get::<_, i64>(6))?;
    for hidden in columns {
        ensure!(hidden? == 0, "不支持隐藏列或生成列");
    }
    Ok(true)
}

fn read(db: &Connection, filter: &Filter<'_>) -> Result<Vec<Value>> {
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA query_only=ON;")?;
    for name in [
        "supervisors",
        "affiliations",
        "departments",
        "institutions",
        "research_topics",
        "supervisor_topics",
        "admission_programs",
        "evidence",
        "source_documents",
    ] {
        ensure!(table(db, name)?, "缺少必需表");
    }
    let current = if table(db, "superseded_notices")? {
        "AND NOT EXISTS (SELECT 1 FROM superseded_notices x WHERE x.proof=p.proof)"
    } else {
        ""
    };
    let cohort = if table(db, "cohort_supervisors")? {
        "WHEN EXISTS (SELECT 1 FROM cohort_supervisors c WHERE c.program=p.id AND c.person=a.person) THEN 'cohort'"
    } else {
        ""
    };
    let directory = if table(db, "directory_faculty")? {
        "WHEN EXISTS (SELECT 1 FROM directory_faculty f WHERE f.program=p.id AND f.person=a.person) THEN 'directory'"
    } else {
        ""
    };
    let scope = if cohort.is_empty() && directory.is_empty() {
        "'department'".to_owned()
    } else {
        format!("CASE {cohort} {directory} ELSE 'department' END")
    };
    // 每条事实只关联它自己的出处，避免院系公告与导师方向相乘。
    let sql = format!(
        "WITH active AS (
            SELECT DISTINCT person,dept FROM affiliations WHERE end IS NULL
         ), facts(person,dept,kind,label,entry_year,proof,scope) AS (
            SELECT person,dept,0,NULL,NULL,proof,NULL FROM affiliations WHERE end IS NULL
            UNION ALL
            SELECT a.person,a.dept,1,r.name,NULL,t.proof,NULL FROM active a
            JOIN supervisor_topics t ON t.person=a.person AND t.end IS NULL
            JOIN research_topics r ON r.id=t.topic
            UNION ALL
            SELECT a.person,a.dept,2,p.name,p.entry_year,p.proof,{scope} FROM active a
            JOIN admission_programs p ON p.dept=a.dept
            WHERE (?1 IS NULL OR p.entry_year=?1) {current}
         )
         SELECT s.id,s.name,i.name,d.id,d.name,f.kind,f.label,f.entry_year,f.scope,
                e.id,u.source_title,u.source_url,u.publication_date
         FROM facts f JOIN supervisors s ON s.id=f.person
         JOIN departments d ON d.id=f.dept JOIN institutions i ON i.id=d.school
         LEFT JOIN evidence e ON e.id=f.proof LEFT JOIN source_documents u ON u.id=e.source
         ORDER BY i.name,d.name,s.name,s.id,d.id,f.kind,f.entry_year DESC,f.label,f.proof"
    );
    let mut stmt = db.prepare(&sql)?;
    let mut rows = stmt.query([filter.year])?;
    let mut results = Vec::new();
    let mut profile: Option<Profile> = None;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let dept: i64 = row.get(3)?;
        if profile
            .as_ref()
            .is_some_and(|p| p.id != id || p.department_id != dept)
        {
            if let Some(p) = profile.take() {
                p.emit(filter, &mut results);
            }
        }
        if profile.is_none() {
            profile = Some(Profile {
                id,
                name: column(row, 1)?,
                school: column(row, 2)?,
                department_id: dept,
                department: column(row, 4)?,
                ..Profile::default()
            });
        }
        if let Some(p) = &mut profile {
            p.add(row)?;
        }
    }
    if let Some(p) = profile {
        p.emit(filter, &mut results);
    }
    Ok(results)
}

fn column(row: &Row<'_>, index: usize) -> rusqlite::Result<String> {
    Ok(row
        .get::<_, Option<String>>(index)?
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .collect())
}

fn web_source(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    if host.is_empty() || host.contains('@') {
        return None;
    }
    Some(url)
}

struct Filter<'a> {
    year: Option<i64>,
    terms: Vec<&'a str>,
}

impl<'a> Filter<'a> {
    fn parse(query: &'a str) -> Result<Self> {
        let mut year = None;
        let mut terms = Vec::new();
        for word in query.split_whitespace() {
            if let Some(v) = word.strip_prefix("year:") {
                ensure!(
                    year.is_none()
                        && v.len() == 4
                        && v.bytes().all(|b| b.is_ascii_digit())
                        && v != "0000",
                    "请指定一个四位入学年份"
                );
                year = Some(v.parse()?);
            } else {
                terms.push(word);
            }
        }
        Ok(Self { year, terms })
    }
}

#[derive(Default)]
struct Profile {
    id: String,
    name: String,
    school: String,
    department_id: i64,
    department: String,
    affiliations: Vec<i64>,
    topics: BTreeSet<String>,
    topic_evidence: Vec<Value>,
    admissions: Vec<Value>,
    evidence: BTreeMap<i64, Value>,
}

impl Profile {
    fn add(&mut self, row: &Row<'_>) -> Result<()> {
        let proof: Option<i64> = row.get(9)?;
        if let Some(id) = proof {
            let url = column(row, 11)?;
            self.evidence.insert(id,json!({
                "id":id,"title":column(row,10)?,"url":web_source(&url),"publication_date":column(row,12)?
            }));
        }
        match row.get::<_, i64>(5)? {
            0 => self.affiliations.extend(proof),
            1 => {
                let name = column(row, 6)?;
                self.topics.insert(name.clone());
                self.topic_evidence
                    .push(json!({"name":name,"evidence_id":proof}));
            }
            _ => {
                let year: Option<i64> = row.get(7)?;
                self.admissions.push(json!({
                    "name":column(row,6)?,"entry_year":year,"scope":column(row,8)?,"evidence_id":proof
                }));
            }
        }
        Ok(())
    }

    fn emit(self, filter: &Filter<'_>, out: &mut Vec<Value>) {
        if filter.year.is_some() && self.admissions.is_empty() {
            return;
        }
        let directions = self
            .topics
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("、");
        let mut detail = vec![
            format!("学校  {}", self.school),
            format!("院系  {}", self.department),
        ];
        if !directions.is_empty() {
            detail.push(format!("方向  {directions}"));
        }
        for p in &self.admissions {
            let year = p["entry_year"]
                .as_i64()
                .map_or_else(|| "年份未知".to_owned(), |y| y.to_string());
            let scope = match p["scope"].as_str() {
                Some("cohort") => "名单列名",
                Some("directory") => "目录列名",
                _ => "院系公告",
            };
            detail.push(format!(
                "{year}  {scope}  {}",
                p["name"].as_str().unwrap_or_default()
            ));
        }
        for (i, e) in &self.evidence {
            detail.push(format!(
                "证据 [{i}]  {}",
                e["title"].as_str().unwrap_or_default()
            ));
            if let Some(url) = e["url"].as_str() {
                detail.push(url.to_owned());
            }
        }
        let searchable = format!("{}\n{}", self.name, detail.join("\n")).to_ascii_lowercase();
        if !filter
            .terms
            .iter()
            .all(|w| searchable.contains(&w.to_ascii_lowercase()))
        {
            return;
        }
        out.push(json!({
            "id":self.id,"title":self.name,"summary":self.school,"detail":detail,
            "school":self.school,"department":self.department,"department_id":self.department_id,
            "topics":self.topics,"affiliation_evidence":self.affiliations,"topic_evidence":self.topic_evidence,
            "admissions":self.admissions,"evidence":self.evidence.into_values().collect::<Vec<_>>()
        }));
    }
}

fn seed(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE institutions(id INTEGER PRIMARY KEY,name TEXT);
         CREATE TABLE departments(id INTEGER PRIMARY KEY,school INTEGER,name TEXT);
         CREATE TABLE supervisors(id TEXT PRIMARY KEY,name TEXT);
         CREATE TABLE affiliations(person TEXT,dept INTEGER,proof INTEGER,end TEXT);
         CREATE TABLE research_topics(id INTEGER PRIMARY KEY,name TEXT);
         CREATE TABLE supervisor_topics(person TEXT,topic INTEGER,proof INTEGER,end TEXT);
         CREATE TABLE admission_programs(id INTEGER PRIMARY KEY,dept INTEGER,name TEXT,entry_year INTEGER,proof INTEGER);
         CREATE TABLE evidence(id INTEGER PRIMARY KEY,source INTEGER);
         CREATE TABLE source_documents(id INTEGER PRIMARY KEY,source_title TEXT,source_url TEXT,publication_date TEXT);
         CREATE TABLE cohort_supervisors(program INTEGER,person TEXT);
         INSERT INTO institutions VALUES(1,'星桥大学'),(2,'澄湾理工学院');
         INSERT INTO departments VALUES(1,1,'物理系'),(2,2,'仪器系');
         INSERT INTO supervisors VALUES('s1','林星屿'),('s2','闻澄');
         INSERT INTO affiliations VALUES('s1',1,1,NULL),('s2',2,2,NULL);
         INSERT INTO research_topics VALUES(1,'量子传感'),(2,'光谱仪器');
         INSERT INTO supervisor_topics VALUES('s1',1,1,NULL),('s2',2,2,NULL);
         INSERT INTO admission_programs VALUES(1,1,'物理学研究生招生',2027,3),(2,2,'仪器研究生招生',NULL,4);
         INSERT INTO cohort_supervisors VALUES(1,'s1');
         INSERT INTO evidence VALUES(1,1),(2,2),(3,3),(4,4);
         INSERT INTO source_documents VALUES
            (1,'量子传感实验室','https://example.org/sensors','2026-08-01'),
            (2,'光谱仪器实验室','https://example.org/optics','2026-09-20'),
            (3,'物理系导师名单','https://example.org/physics','2026-10-20'),
            (4,'仪器系公告','https://example.org/instruments','2026-11-08');"
    )?;
    Ok(())
}
