use super::*;
use std::{
    io::{Read, Write},
    thread,
    time::{Duration, Instant},
};

const INPUT_LIMIT: u64 = 32 * 1024 * 1024;
const TEXT_LIMIT: usize = 1024 * 1024;

#[derive(PartialEq)]
struct Target {
    record: String,
    id: String,
    stored: String,
    hash: String,
    media: String,
    previous: Option<i64>,
}

fn target(db: &Connection, record: &str, file: Option<&str>) -> Result<Target> {
    writable(db)?;
    let mut stmt = db.prepare(
        "SELECT f.id, min(l.path), f.content_hash, f.media_type, f.size, x.rowid
         FROM record_files a JOIN files f ON f.id=a.file_id
         JOIN locations l ON l.file_id=f.id AND l.state='available'
         LEFT JOIN extractions x ON x.file_id=f.id
         WHERE a.record_id=?1 AND (?2 IS NULL OR f.id=?2)
           AND f.media_type IN ('application/pdf','image/jpeg','image/png','image/bmp')
         GROUP BY f.id LIMIT 2",
    )?;
    let mut rows = stmt.query(params![record, file])?;
    let row = rows
        .next()?
        .context("请选择已扫描的 PDF、PNG、JPEG 或 BMP")?;
    ensure!(row.get::<_, u64>(4)? <= INPUT_LIMIT, "识别上限为 32 MiB");
    let value = Target {
        record: record.to_owned(),
        id: row.get(0)?,
        stored: row.get(1)?,
        hash: row.get(2)?,
        media: row.get(3)?,
        previous: row.get(5)?,
    };
    ensure!(rows.next()?.is_none(), "有多个附件，请选择单个文件");
    Ok(value)
}

fn checked(db: &Connection, t: &Target) -> Result<PathBuf> {
    let (path, meta, _) = find_path(db, &t.record, true, Some(&t.stored))?;
    ensure!(meta["original"] == true, "无法读取原件");
    Ok(path)
}

struct Output {
    body: String,
    engine: &'static str,
    language: String,
    pdf_pages: Vec<usize>,
}

pub struct Preview {
    target: Target,
    output: Output,
    pages: usize,
}

impl Preview {
    fn method(&self) -> &'static str {
        if self.output.pdf_pages.len() == self.pages {
            "pdf"
        } else {
            "ocr"
        }
    }

    pub fn details(&self) -> Value {
        json!({"record_id":self.target.record, "file_id":self.target.id,
            "path":self.target.stored, "method":self.method(), "language":self.output.language,
            "engine":self.output.engine, "pages":self.pages, "pdf_pages":self.output.pdf_pages,
            "body":self.output.body, "review_state":"pending", "indexed":false})
    }

    pub fn apply(self, db: &Connection) -> Result<Value> {
        let tx = immediate(db)?;
        let t = &self.target;
        ensure!(
            target(&tx, &t.record, Some(&t.id))? == *t,
            "附件或索引已变化，请重试"
        );
        checked(&tx, t)?;
        let direct = self
            .output
            .pdf_pages
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let n = tx.execute(
            "UPDATE files SET body=?1,extraction_state='indexed'
            WHERE id=?2 AND content_hash=?3 AND extraction_state!='indexed'",
            params![self.output.body, t.id, t.hash],
        )?;
        ensure!(n == 1, "文件已有正文索引");
        tx.execute(
            "INSERT INTO extractions(file_id,method,engine,language,pages,pdf_pages)
            VALUES(?,?,?,?,?,?)",
            params![
                t.id,
                self.method(),
                self.output.engine,
                self.output.language,
                self.pages,
                direct
            ],
        )?;
        crate::memory::observe(&tx, &t.id, Path::new(&t.stored), &self.output.body)?;
        crate::materials::observe(&tx, &t.id, Path::new(&t.stored), &self.output.body)?;
        tx.commit()?;
        Ok(
            json!({"file_id":t.id,"method":self.method(),"pages":self.pages,"indexed":true,"review_state":"pending"}),
        )
    }
}

fn chinese(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

fn normalize(page: &str) -> String {
    let mut text = String::with_capacity(page.len());
    let mut prev = false;
    let mut spaces = 0;
    for c in page.chars() {
        if c == ' ' {
            spaces += 1;
            continue;
        }
        if c.is_control() && !matches!(c, '\t' | '\n') {
            continue;
        }
        if !(prev && chinese(c)) {
            text.extend(std::iter::repeat_n(' ', spaces));
        }
        spaces = 0;
        text.push(c);
        prev = chinese(c);
    }
    text.trim().to_owned()
}

fn finish(t: Target, mut output: Output) -> Result<Preview> {
    ensure!(output.body.len() <= TEXT_LIMIT, "识别结果超过 1 MiB");
    let pages = output.body.split('\u{c}').count();
    ensure!(pages <= 32, "单份识别上限为 32 页");
    output.body = output
        .body
        .split('\u{c}')
        .map(normalize)
        .collect::<Vec<_>>()
        .join("\u{c}");
    ensure!(!output.body.trim().is_empty(), "未识别到文字");
    ensure!(
        !scanner::sensitive(output.body.as_bytes()),
        "内容可能包含凭据，已跳过"
    );
    Ok(Preview {
        target: t,
        output,
        pages,
    })
}

pub fn indexed(db: &Connection, record: &str, file: Option<&str>) -> Result<Value> {
    let mut stmt=db.prepare(
        "SELECT f.id,f.body,coalesce(x.method,'index'),x.engine,x.language,coalesce(x.pages,1),x.pdf_pages,
            (SELECT count(*) FROM record_files a WHERE a.file_id=f.id),
            (SELECT count(*) FROM handoffs WHERE kind='text' AND target IN (
                SELECT record_id FROM record_files b WHERE b.file_id=f.id)),
            (SELECT count(*) FROM revisit_clues WHERE file_id=f.id),
            (SELECT count(*) FROM material_groups WHERE source=f.id AND state!='applied')
         FROM record_files a JOIN files f ON f.id=a.file_id
         LEFT JOIN extractions x ON x.file_id=f.id
         WHERE a.record_id=?1 AND (?2 IS NULL OR f.id=?2) AND f.extraction_state='indexed' LIMIT 2"
    )?;
    let mut rows = stmt.query(params![record, file])?;
    let row = rows.next()?.context("没有已索引的正文")?;
    let value = json!({"record_id":record,"file_id":row.get::<_,String>(0)?,
        "body":row.get::<_,String>(1)?,"method":row.get::<_,String>(2)?,
        "engine":row.get::<_,Option<String>>(3)?,"language":row.get::<_,Option<String>>(4)?,
        "pages":row.get::<_,u32>(5)?,"pdf_pages":row.get::<_,Option<String>>(6)?,
        "linked_records":row.get::<_,usize>(7)?,"review_state":"pending",
        "handoffs":row.get::<_,usize>(8)?,"clues":row.get::<_,usize>(9)?,"groups":row.get::<_,usize>(10)?});
    ensure!(rows.next()?.is_none(), "请指定一个附件");
    Ok(value)
}

pub fn clear(db: &Connection, expected: &Value) -> Result<Value> {
    writable(db)?;
    let tx = immediate(db)?;
    let id = expected["record_id"].as_str().context("缺少档案编号")?;
    let file = expected["file_id"].as_str().context("缺少附件编号")?;
    ensure!(*expected == indexed(&tx, id, Some(file))?, "识别索引已变化");
    tx.execute("DELETE FROM extractions WHERE file_id=?", [file])?;
    tx.execute(
        "DELETE FROM handoffs WHERE kind='text' AND target IN (
        SELECT record_id FROM record_files WHERE file_id=?)",
        [file],
    )?;
    tx.execute(
        "UPDATE files SET body='',extraction_state='unindexed' WHERE id=?",
        [file],
    )?;
    tx.execute("DELETE FROM revisit_clues WHERE file_id=?", [file])?;
    tx.execute(
        "DELETE FROM material_groups WHERE source=? AND state!='applied'",
        [file],
    )?;
    tx.execute(
        "UPDATE material_groups SET snippet='' WHERE source=?",
        [file],
    )?;
    tx.commit()?;
    Ok(json!({"file_id":file,"indexed":false,"originals_untouched":true,"backups_retained":true}))
}

pub fn preview(
    db: &Connection,
    record: &str,
    file: Option<&str>,
    language: &str,
    cancel: &AtomicBool,
) -> Result<Preview> {
    ensure!(
        matches!(language, "auto" | "zh" | "en"),
        "请选择 auto、zh 或 en"
    );
    let t = target(db, record, file)?;
    ensure!(t.previous.is_none(), "附件已有识别索引");
    let path = checked(db, &t)?;
    let mut bytes = Vec::new();
    checked_file(&path)?
        .take(INPUT_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= INPUT_LIMIT && format!("{:x}", Sha256::digest(&bytes)) == t.hash,
        "原件已改变，请重新扫描"
    );
    let pdf = t.media == "application/pdf";
    ensure!(
        if pdf {
            bytes.starts_with(b"%PDF-")
        } else {
            bytes.starts_with(b"BM")
                || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                || bytes.starts_with(b"\xff\xd8\xff")
        },
        "附件格式与文件名不匹配"
    );
    let runner = Runner {
        cancel,
        deadline: Instant::now() + Duration::from_secs(120),
    };
    let output = runner.extract(&bytes, pdf, language)?;
    finish(t, output)
}

struct Runner<'a> {
    cancel: &'a AtomicBool,
    deadline: Instant,
}

impl Runner<'_> {
    fn run(&self, command: &mut Command, data: &[u8], limit: usize) -> Result<Vec<u8>> {
        ensure!(!self.cancel.load(Ordering::Relaxed), "已取消");
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("本地识别工具不可用")?;
        let mut input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        thread::scope(|scope| {
            let writer = scope.spawn(move || input.write_all(data));
            let reader = scope.spawn(move || {
                let mut buffer = Vec::new();
                output
                    .take((limit + 1) as u64)
                    .read_to_end(&mut buffer)
                    .map(|_| buffer)
            });
            let status = loop {
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                if self.cancel.load(Ordering::Relaxed) || Instant::now() >= self.deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    bail!("识别已取消或超时");
                }
                thread::sleep(Duration::from_millis(30));
            };
            let bytes = reader
                .join()
                .map_err(|_| anyhow::anyhow!("读取识别结果失败"))??;
            ensure!(bytes.len() <= limit, "识别数据超过上限");
            if !status.success() {
                bail!(match status.code() {
                    Some(12) => "未安装所选识别语言",
                    Some(13) => "图片尺寸超过引擎上限",
                    Some(14) => "单份识别上限为 32 页",
                    _ => "本地识别失败，请检查文件格式、引擎和语言包",
                });
            }
            writer
                .join()
                .map_err(|_| anyhow::anyhow!("传递图像失败"))??;
            Ok(bytes)
        })
    }

    #[cfg(windows)]
    fn extract(&self, bytes: &[u8], pdf: bool, language: &str) -> Result<Output> {
        use std::os::windows::{ffi::OsStringExt, process::CommandExt};
        use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
        let mut dir = [0u16; 1024];
        let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
        ensure!(n > 0 && n < dir.len(), "系统目录不可用");
        let sys = PathBuf::from(std::ffi::OsString::from_wide(&dir[..n]));
        let mut cmd = Command::new(sys.join(r"WindowsPowerShell\v1.0\powershell.exe"));
        cmd.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("recognize.ps1"),
        ])
        .current_dir(&sys)
        .creation_flags(0x08000000)
        .env(
            "OLYMPUS_OCR_LANGUAGE",
            match language {
                "zh" => "zh-Hans-CN",
                "en" => "en-US",
                _ => "auto",
            },
        )
        .env("OLYMPUS_OCR_PDF", if pdf { "1" } else { "0" });
        let text = String::from_utf8(self.run(&mut cmd, bytes, TEXT_LIMIT + 128)?)?;
        let (lang, body) = text.split_once('\n').context("识别引擎没有返回结果")?;
        Ok(Output {
            body: body.to_owned(),
            engine: "Windows.Media.Ocr",
            language: lang.trim().to_owned(),
            pdf_pages: vec![],
        })
    }

    #[cfg(target_os = "linux")]
    fn extract(&self, bytes: &[u8], pdf: bool, language: &str) -> Result<Output> {
        let dir = std::env::var_os("OLYMPUS_OCR_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/usr/bin"));
        ensure!(dir.is_absolute(), "识别工具目录须为绝对路径");
        let tool = |exe: &str| -> Result<Command> {
            let path = dir.join(exe);
            ensure!(path.is_file(), "请安装本机识别工具 {exe}");
            let mut command = Command::new(path);
            command.current_dir("/").env("OMP_THREAD_LIMIT", "2");
            Ok(command)
        };
        let lang = match language {
            "zh" => "chi_sim",
            "en" => "eng",
            _ => "chi_sim+eng",
        };
        let recognize = |image: &[u8]| -> Result<String> {
            let mut cmd = tool("tesseract")?;
            cmd.args(["stdin", "stdout", "-l", lang]);
            let text = String::from_utf8(self.run(&mut cmd, image, TEXT_LIMIT)?)?;
            Ok(text.replace('\u{c}', "\n"))
        };
        if !pdf {
            return Ok(Output {
                body: recognize(bytes)?,
                engine: "Tesseract",
                language: lang.to_owned(),
                pdf_pages: vec![],
            });
        }
        let mut cmd = tool("pdftotext")?;
        cmd.args(["-f", "1", "-l", "33", "-enc", "UTF-8", "-", "-"]);
        let raw = String::from_utf8(self.run(&mut cmd, bytes, TEXT_LIMIT)?)?;
        let pages: Vec<&str> = raw.split_terminator('\u{c}').collect();
        ensure!(
            !pages.is_empty() && pages.len() <= 32,
            "请选择 1 至 32 页的 PDF"
        );
        let mut pdf_pages = vec![];
        let mut body = String::new();
        for (i, text) in pages.iter().enumerate() {
            if i > 0 {
                body.push('\u{c}');
            }
            if text.trim().is_empty() {
                let p = (i + 1).to_string();
                let mut cmd = tool("pdftoppm")?;
                cmd.args([
                    "-singlefile",
                    "-f",
                    &p,
                    "-l",
                    &p,
                    "-scale-to",
                    "2400",
                    "-png",
                    "-",
                ]);
                let image = self.run(&mut cmd, bytes, INPUT_LIMIT as usize)?;
                body.push_str(&recognize(&image)?);
            } else {
                body.push_str(text);
                pdf_pages.push(i + 1);
            }
            ensure!(body.len() <= TEXT_LIMIT, "识别结果超过 1 MiB");
        }
        let direct = pdf_pages.len() == pages.len();
        Ok(Output {
            body,
            pdf_pages,
            engine: if direct {
                "Poppler"
            } else {
                "Poppler + Tesseract"
            },
            language: if direct {
                String::new()
            } else {
                lang.to_owned()
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_spacing_and_limits() {
        assert_eq!(
            normalize(" 星 桥  赛  ORBIT 9841 \r\n双 峰 "),
            "星桥赛  ORBIT 9841 \n双峰"
        );
        assert!(scanner::sensitive(
            format!("{}api_key=example", "x".repeat(8400)).as_bytes()
        ));
    }

    #[test]
    fn preview_rechecks_scope_and_preserves_manual_evidence() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("001.png");
        let db = Connection::open_in_memory()?;
        crate::db::migrate(&db)?;
        let root = add_root(&db, dir.path(), None)?;
        let contents = b"\x89PNG\r\n\x1a\nsample";
        fs::write(&path, contents)?;
        scan(&db, &AtomicBool::new(false), |_| {})?;
        let id: String = db.query_row("SELECT id FROM files", [], |r| r.get(0))?;
        let make = || {
            finish(
                target(&db, &id, None)?,
                Output {
                    body: "星 桥\nORBIT".into(),
                    engine: "fixture",
                    language: "zh".into(),
                    pdf_pages: vec![],
                },
            )
        };
        db.execute("INSERT INTO evidence(id,record_id,field,value,review_state) VALUES('e',?,'赛事','星桥','verified')",[&id])?;
        let cancelled = make()?;
        assert_eq!(cancelled.details()["indexed"], false);
        drop(cancelled);
        assert!(!db
            .prepare("SELECT 1 FROM files WHERE body!=''")?
            .exists([])?);
        let changed = make()?;
        fs::write(&path, b"modified")?;
        assert!(changed.apply(&db).is_err());
        fs::write(&path, contents)?;
        let stale = make()?;
        make()?.apply(&db)?;
        assert!(stale.apply(&db).is_err());
        assert!(db
            .prepare("SELECT 1 FROM evidence WHERE id='e' AND review_state='verified'")?
            .exists([])?);
        assert!(db
            .prepare("SELECT 1 FROM files WHERE body LIKE '星桥%'")?
            .exists([])?);
        let body = indexed(&db, &id, None)?;
        assert_eq!(body["body"], "星桥\nORBIT");
        assert_eq!(clear(&db, &body)?["indexed"], false);
        assert!(indexed(&db, &id, None).is_err());
        assert!(clear(&db, &body).is_err());
        assert_eq!(fs::read(&path)?, contents);
        make()?.apply(&db)?;
        remove_root(&db, root["id"].as_str().unwrap())?;
        assert!(!db.prepare("SELECT 1 FROM extractions")?.exists([])?);
        assert_eq!(fs::read(path)?, contents);
        Ok(())
    }
}
