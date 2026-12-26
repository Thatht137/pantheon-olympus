use super::*;
use tempfile::tempdir;

fn workspace(mode: &str) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT)")
        .unwrap();
    db.execute("INSERT INTO settings VALUES('mode',?1)", [mode])
        .unwrap();
    db
}

#[test]
fn static_snapshot_maps_evidence_without_reading_private_reviews() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("招生%2F #1.sqlite");
    let local = workspace("local");
    {
        let src = Connection::open(&path).unwrap();
        seed(&src).unwrap();
        src.execute_batch(
            "ALTER TABLE supervisors ADD COLUMN note TEXT DEFAULT 'PRIVATE_NOTE';
             ALTER TABLE supervisors ADD COLUMN tags TEXT DEFAULT 'PRIVATE_TAG';
             ALTER TABLE evidence ADD COLUMN evidence_summary TEXT DEFAULT 'PRIVATE_TEXT';
             CREATE TABLE scores(value INTEGER,reason TEXT);
             INSERT INTO scores VALUES(5,'PRIVATE_SCORE');
             CREATE TABLE target_institutions(name TEXT);
             INSERT INTO target_institutions VALUES('PRIVATE_TARGET');
             INSERT INTO research_topics VALUES(3,'LabBench');
             INSERT INTO supervisor_topics VALUES('s1',3,1,NULL);
             INSERT INTO affiliations VALUES('s1',2,2,'2024-01-01');
             INSERT INTO supervisor_topics VALUES('s1',2,2,'2024-01-01');",
        )
        .unwrap();
    }
    let before = fs::read(&path).unwrap();
    let stamp = snapshot_stamp(&path).unwrap();
    let result = browse(&local, Some(&path), "星桥 labbench 传感 year:2027").unwrap();
    assert_eq!(result["timestamp_basis"], "snapshot_mtime");
    assert_eq!(result["rows"].as_array().unwrap().len(), 1);
    let row = &result["rows"][0];
    assert_eq!(row["title"], "林星屿");
    assert_eq!(row["school"], "星桥大学");
    assert_eq!(row["department"], "物理系");
    assert_eq!(row["topics"], json!(["LabBench", "量子传感"]));
    assert_eq!(row["admissions"][0]["entry_year"], 2027);
    assert_eq!(row["admissions"][0]["scope"], "cohort");
    assert_eq!(row["admissions"][0]["evidence_id"], 3);
    assert_eq!(row["evidence"][1]["url"], "https://example.org/physics");
    assert!(!result.to_string().contains("PRIVATE_"));
    assert!(!result.to_string().contains("招生%2F"));
    for q in ["PRIVATE_", "year:2026", "' OR 1=1 --"] {
        assert_eq!(browse(&local, Some(&path), q).unwrap()["rows"], json!([]));
    }
    assert!(browse(&local, Some(&path), "year:27").is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(snapshot_stamp(&path).unwrap(), stamp);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    assert_eq!(
        local
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type='table'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}

#[test]
fn demo_ignores_paths_and_unknown_workspace_is_denied() {
    let absent = Path::new("no-external-file.sqlite");
    let data = browse(&workspace("demo"), Some(absent), "光谱").unwrap();
    assert_eq!(data["timestamp_basis"], "demo");
    let notice = &data["rows"][0]["admissions"][0];
    assert!(notice["entry_year"].is_null());
    assert_eq!(notice["scope"], "department");
    assert!(browse(&workspace("local"), None, "").is_err());
    assert!(browse(&workspace("unknown"), Some(absent), "").is_err());
    assert!(browse(&workspace("local"), Some(absent), "").is_err());
}

#[test]
fn superseded_notices_are_excluded_and_directory_is_not_a_cohort() {
    let src = Connection::open_in_memory().unwrap();
    seed(&src).unwrap();
    src.execute_batch(
        "CREATE TABLE superseded_notices(proof INTEGER PRIMARY KEY);
         INSERT INTO superseded_notices VALUES(3);
         CREATE TABLE directory_faculty(program INTEGER,person TEXT);
         INSERT INTO directory_faculty VALUES(2,'s2');",
    )
    .unwrap();
    let all = read(&src, &Filter::parse("").unwrap()).unwrap();
    let first = all.iter().find(|r| r["id"] == "s1").unwrap();
    assert_eq!(first["admissions"], json!([]));
    assert!(!first.to_string().contains("example.org/physics"));
    let second = all.iter().find(|r| r["id"] == "s2").unwrap();
    assert_eq!(second["admissions"][0]["scope"], "directory");
    assert!(src
        .execute("INSERT INTO supervisors VALUES('new','ignored')", [])
        .is_err());
}

#[test]
fn rejects_journals_wal_and_non_tables() {
    let dir = tempdir().unwrap();
    let local = workspace("local");
    for suffix in ["-wal", "-shm", "-journal"] {
        let file = format!("sample{suffix}.sqlite");
        let path = dir.path().join(&file);
        seed(&Connection::open(&path).unwrap()).unwrap();
        let sidecar = dir.path().join(format!("{file}{suffix}"));
        fs::write(&sidecar, b"SYNTHETIC").unwrap();
        assert!(browse(&local, Some(&path), "").is_err());
        assert_eq!(fs::read(sidecar).unwrap(), b"SYNTHETIC");
    }
    let wal = dir.path().join("wal.sqlite");
    {
        let src = Connection::open(&wal).unwrap();
        src.pragma_update(None, "journal_mode", "WAL").unwrap();
        seed(&src).unwrap();
    }
    assert!(browse(&local, Some(&wal), "").is_err());
    let invalid = dir.path().join("invalid.sqlite");
    {
        let src = Connection::open(&invalid).unwrap();
        seed(&src).unwrap();
        src.execute_batch(
            "ALTER TABLE supervisors RENAME TO local_data;
             CREATE VIEW supervisors AS SELECT id,'PRIVATE_NOTE' AS name FROM local_data;",
        )
        .unwrap();
    }
    let err = browse(&local, Some(&invalid), "").unwrap_err();
    assert!(!err.to_string().contains("PRIVATE_NOTE"));
}
