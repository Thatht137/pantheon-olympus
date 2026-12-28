use super::*;
fn field<'a>(r: &'a Value, k: &str) -> &'a str {
    r[k].as_str().unwrap_or_default()
}

#[derive(Default)]
pub struct Excerpt {
    pub paths: Vec<Value>,
    pub first: usize,
    pub hit: Option<usize>,
    pub lines: Vec<String>,
}

pub fn read(db: &Connection, file: &str, path: &str) -> Result<Option<String>> {
    Ok(db.query_row("SELECT f.body FROM files f JOIN locations l ON l.file_id=f.id
        WHERE f.id=? AND l.path=? AND l.state='available' AND f.extraction_state='indexed' AND length(f.body)>0",
        [file,path],|row|row.get(0)).optional()?)
}

fn context(body: &str, hit: Option<usize>, term: &str) -> Excerpt {
    let first = hit.unwrap_or(0).saturating_sub(3);
    let lines = body
        .lines()
        .skip(first)
        .take(if hit.is_some() { 20 } else { 6 })
        .map(|s| {
            // 保住超长行里的命中词。
            let mut chars = s.chars();
            if chars.nth(240).is_none() {
                return s.to_string();
            }
            let i = s.to_ascii_lowercase().find(term).unwrap_or_default();
            let start = s[..i].char_indices().rev().nth(70).map_or(0, |(i, _)| i);
            let mut line = s[start..].chars().take(240).collect::<String>();
            if start + line.len() < s.len() {
                line.push('…')
            }
            if start > 0 {
                line.insert(0, '…')
            }
            line
        })
        .collect();
    Excerpt {
        first,
        hit,
        lines,
        ..Excerpt::default()
    }
}

pub fn fetch(db: &Connection, row: &Value, query: Option<&str>) -> Result<Excerpt> {
    let id = field(row, "id");
    let file = field(row, "file_id");
    let case = row["case"] == 1;
    let path = field(row, "path");
    let mut paths = if case {
        rows(db,"SELECT l.path,l.file_id FROM material_groups g JOIN material_files a ON a.group_id=g.id
            JOIN locations l ON l.file_id=a.file_id WHERE g.id=? AND g.source=? AND g.fingerprint=?
            AND l.state='available' ORDER BY a.file_id=g.source DESC,l.path",
            [id,field(row,"source"),field(row,"fingerprint")])?
    } else if !file.is_empty() && !path.is_empty() {
        rows(
            db,
            "SELECT path,file_id FROM locations WHERE file_id=? AND path=? AND state='available'",
            [file, path],
        )?
    } else {
        rows(
            db,
            "SELECT l.path,l.file_id FROM record_files a JOIN locations l ON l.file_id=a.file_id
            WHERE a.record_id=? AND l.state='available' ORDER BY l.path",
            [id],
        )?
    };
    let term = query
        .unwrap_or_default()
        .split_whitespace()
        .find(|w| !condition(w))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut excerpt = Excerpt::default();
    let mut seen = std::collections::HashSet::new();
    for (i, p) in paths.iter().enumerate() {
        let file = field(p, "file_id");
        if !seen.insert(file) || case && file != field(row, "source") {
            continue;
        }
        let Some(body) = read(db, file, field(p, "path"))? else {
            continue;
        };
        let hit = if case {
            if format!("{:x}", Sha256::digest(body.as_bytes())) != field(row, "fingerprint") {
                continue;
            }
            let n = field(row, "locator")
                .split_whitespace()
                .rev()
                .nth(1)
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1));
            n.filter(|n| {
                body.lines()
                    .nth(*n)
                    .is_some_and(|s| s.trim() == field(row, "snippet"))
            })
        } else if !term.is_empty() {
            body.lines()
                .position(|s| s.to_ascii_lowercase().contains(&term))
        } else {
            None
        };
        if hit.is_none() && (case || query.is_some() && row["kind"] != "file") {
            continue;
        }
        excerpt = context(&body, hit, &term);
        paths[..=i].rotate_right(1);
        break;
    }
    distinguish_files(&mut paths, "path");
    for p in &mut paths {
        if !p["short_path"].is_string() {
            p["short_path"] = json!(Path::new(field(p, "path"))
                .file_name()
                .and_then(|s| s.to_str()));
        }
    }
    excerpt.paths = paths;
    Ok(excerpt)
}
