use super::*;
use crossterm::event::{KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{backend::TestBackend, Terminal};
use rusqlite::Connection;
use std::fs;
use unicode_width::UnicodeWidthStr;

fn press(deck: &mut Deck, k: Key) {
    deck.handle(Event::Key(KeyEvent::new(k, KeyModifiers::NONE)))
        .unwrap()
}
fn shortcut(deck: &mut Deck, k: char) {
    deck.handle(Event::Key(KeyEvent::new(
        Key::Char(k),
        KeyModifiers::CONTROL,
    )))
    .unwrap()
}
fn input(deck: &mut Deck, text: &str) {
    deck.handle(Event::Paste(text.into())).unwrap();
    press(deck, Key::Enter);
}
fn click(deck: &mut Deck, x: u16, y: u16) {
    deck.handle(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    }))
    .unwrap()
}
fn fixture(count: usize) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db::migrate(&db).unwrap();
    db.execute("INSERT INTO settings VALUES('mode','local')", [])
        .unwrap();
    for n in 0..count {
        db.execute(
            "INSERT INTO records(id,title,kind,number) VALUES(?1,?2,'project',?3)",
            rusqlite::params![format!("proj{n}"), format!("合成项目{n:02}"), n],
        )
        .unwrap();
    }
    db
}
fn dashboard(db: &Connection) -> Deck<'_> {
    Deck::new(App::prepare(db, "scratch", Look::new(false, false), false).unwrap()).unwrap()
}
fn render(deck: &mut Deck, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| deck.draw(f)).unwrap();
    let mut out = String::new();
    for row in t.backend().buffer().content().chunks(w.into()) {
        let mut skip = 0;
        for cell in row {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            out.push_str(cell.symbol());
            skip = cell.symbol().width().saturating_sub(1);
        }
        out.push('\n');
    }
    out
}
fn snapshot(name: &str, text: &str) {
    if let Some(dir) = std::env::var_os("OLYMPUS_SNAPSHOT_DIR") {
        let dir = std::path::PathBuf::from(dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("{name}.txt")), text).unwrap();
    }
}
const SIZES: [(u16, u16); 5] = [(80, 24), (112, 30), (136, 31), (144, 42), (180, 55)];

#[test]
fn home_rects_and_stable_context() {
    let g = Grid::new(Rect::new(0, 0, 136, 31), Zone::Main, true);
    assert_eq!(g.cpu, Rect::new(0, 1, 57, 7));
    assert_eq!(g.memory, Rect::new(57, 1, 36, 7));
    assert_eq!(g.io, Rect::new(93, 1, 43, 7));
    assert_eq!(g.nav, Rect::new(0, 8, 20, 22));
    assert_eq!(g.main, Rect::new(20, 8, 73, 14));
    assert_eq!(g.detail, Rect::new(93, 8, 43, 14));
    assert_eq!(g.events, Rect::new(20, 22, 116, 8));
    let db = fixture(28);
    ws::configure(&db, "proj21", "next_step", "测试空载噪声").unwrap();
    ws::remember(&db, "proj21", "project", "复测步骤.txt", "OPEN").unwrap();
    let mut deck = dashboard(&db);
    assert_eq!(deck.id(), "proj21");
    for (w, h) in SIZES {
        let text = render(&mut deck, w, h);
        snapshot(&format!("home-{w}x{h}"), &text);
        assert!(!text.contains("新发现"));
        assert!(text.contains("合成项目21"));
        assert!(text.lines().last().unwrap().contains("查找"));
        assert!(!text.lines().last().unwrap().contains("Enter"));
        if w >= 114 {
            assert!(text.contains("测试空载噪声"));
        }
        for p in PAGES {
            let mut d = dashboard(&db);
            d.navigate(p).unwrap();
            let page = render(&mut d, w, h);
            snapshot(&format!("{}-{w}x{h}", p.en()), &page);
        }
    }
    for n in 0..6 {
        let text = render(&mut deck, 136, 31);
        snapshot(&format!("theme-{n}"), &text);
        press(&mut deck, Key::F(3));
    }
    press(&mut deck, Key::Down);
    assert!(!render(&mut deck, 136, 31).contains("测试空载噪声"));
    click(&mut deck, 31, 10);
    assert!(!deck.id().is_empty());
    assert_eq!(ws::last(&db).unwrap().as_deref(), Some("proj21"));
    for (w, h) in [(36, 9), (78, 21), (1, 1), (10, 4)] {
        render(&mut deck, w, h);
    }
}

#[test]
fn windows_line_endings_keep_blank_lines_and_escape_single_controls() {
    assert_eq!(wrap("甲\r\n\r\n乙\r\n", 12), ["甲", "", "乙", ""]);
    assert_eq!(wrap("甲\n\n乙\n", 12), ["甲", "", "乙", ""]);
    assert_eq!(wrap("甲\r乙", 12), [r"甲\r乙"]);
    assert_eq!(wrap("", 12), [""]);
}

#[test]
fn long_document_and_sources_scroll_independently_after_end() {
    let db = fixture(0);
    let mut deck = dashboard(&db);
    let text = (1..=70)
        .map(|n| format!("波形 {n:03}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    let links = (1..=70)
        .map(|n| json!({"title":format!("附件 {n:03}")}))
        .collect::<Vec<_>>();
    let file = json!({
        "kind":"file","path":"fixture/样本.txt","title":"样本.txt",
        "owner":"实验室","next_step":"核对采样率","snippet":text,"links":links
    });
    for (w, h) in SIZES {
        deck.view = View::new(Page::Detail, vec![file.clone()]);
        let first = render(&mut deck, w, h);
        assert!(first.contains("波形 001") && !first.contains(r"\r"));
        press(&mut deck, Key::End);
        assert!(render(&mut deck, w, h).contains("波形 070"));
        press(&mut deck, Key::Up);
        let up = render(&mut deck, w, h);
        assert!(up.contains("波形 069") && !up.contains("波形 070"));
        let top = deck.view.body_scroll;
        press(&mut deck, Key::Char('3'));
        assert!(render(&mut deck, w, h).contains("核对采样率"));
        press(&mut deck, Key::End);
        let last = render(&mut deck, w, h);
        assert!(last.contains("附件 070") && last.contains("波形 069"));
        press(&mut deck, Key::Up);
        let up = render(&mut deck, w, h);
        assert!(up.contains("附件 069") && !up.contains("附件 070"));
        assert_eq!(deck.view.body_scroll, top);
        snapshot(&format!("source-{w}x{h}"), &up);
    }
}

#[test]
fn unlinked_notes_do_not_offer_a_project() -> Result<()> {
    let db = fixture(1);
    let id = ws::capture(&db, "自己记的一句话", "", "")?;
    assert!(ws::capture_source(&db, &id)?.is_none());
    let mut deck = dashboard(&db);
    deck.detail(&id)?;
    press(&mut deck, Key::Char('3'));
    press(&mut deck, Key::Enter);
    assert_eq!(deck.id(), id);
    Ok(())
}

#[test]
fn real_files_note_search_back_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("回声测试");
    fs::create_dir(&dir).unwrap();
    for i in 1..=4 {
        fs::write(dir.join(format!("0{i}.txt")), format!("第{i}步")).unwrap();
    }
    let db = fixture(0);
    let project = crate::register(&db, &dir).unwrap();
    files::scan(&db, &AtomicBool::new(false), |_| {}).unwrap();
    let mut deck = dashboard(&db);
    press(&mut deck, Key::Enter);
    assert_eq!(deck.view.docs.len(), 4);
    for _ in 0..3 {
        press(&mut deck, Key::Down);
    }
    assert_eq!(deck.doc().unwrap()["title"], "03.txt");
    shortcut(&mut deck, 'n');
    input(&mut deck, "双峰会不会来自采样？");
    assert!(deck.modal.is_none(), "{}", deck.old.message);
    assert_eq!(deck.doc().unwrap()["title"], "03.txt");
    let note_id = deck.last_note.clone();
    let src: String = db
        .query_row(
            "SELECT anchor FROM captures WHERE record_id=?",
            [&note_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(src.ends_with("03.txt"));
    shortcut(&mut deck, 'k');
    input(&mut deck, "双峰");
    assert_eq!(deck.id(), note_id);
    press(&mut deck, Key::Enter);
    let detail = render(&mut deck, 136, 31);
    assert!(detail.contains("03.txt") && detail.contains("回声测试"));
    press(&mut deck, Key::Char('3'));
    press(&mut deck, Key::Enter);
    assert_eq!(deck.id(), project["id"]);
    assert_eq!(deck.doc().unwrap()["title"], "03.txt");
    press(&mut deck, Key::Esc);
    assert_eq!(deck.id(), note_id);
    assert_eq!(deck.view.zone, Zone::Side);
    press(&mut deck, Key::Esc);
    assert_eq!(deck.view.query, "双峰");
    press(&mut deck, Key::Esc);
    assert_eq!(deck.doc().unwrap()["title"], "03.txt");
    press(&mut deck, Key::Enter);
    press(&mut deck, Key::Esc);
    press(&mut deck, Key::Char('.'));
    input(&mut deck, "先测空载噪声");
    press(&mut deck, Key::Char('?'));
    press(&mut deck, Key::Esc);
    drop(deck);
    let mut next = dashboard(&db);
    assert_eq!(next.id(), project["id"]);
    assert!(render(&mut next, 136, 31).contains("先测空载噪声"));
    press(&mut next, Key::Enter);
    assert_eq!(next.doc().unwrap()["title"], "03.txt");
    press(&mut next, Key::Enter);
    assert_eq!(next.current()["snippet"], "第3步");
    assert_eq!(next.current()["next_step"], "先测空载噪声");
    assert_eq!(ws::find(&db, "双峰", false).unwrap().len(), 1);
    assert_eq!(fs::read_to_string(dir.join("03.txt")).unwrap(), "第3步");
}
#[test]
fn notes_cancel_keep_remove_context_and_undo() {
    let db = fixture(3);
    let mut deck = dashboard(&db);
    shortcut(&mut deck, 'n');
    deck.handle(Event::Paste("q123草稿".to_owned())).unwrap();
    press(&mut deck, Key::Esc);
    press(&mut deck, Key::Down);
    press(&mut deck, Key::Enter);
    assert_eq!(deck.draft, "q123草稿");
    shortcut(&mut deck, 'n');
    press(&mut deck, Key::Tab);
    press(&mut deck, Key::Enter);
    assert!(db
        .prepare("SELECT 1 FROM captures WHERE source_id IS NULL AND anchor=''")
        .unwrap()
        .exists([])
        .unwrap());
    assert!(ws::last(&db).unwrap().is_none());
    shortcut(&mut deck, 'z');
    assert!(ws::find(&db, "草稿", false).unwrap().is_empty());
    assert!(!deck.close);
    deck.draft = "留存".into();
    press(&mut deck, Key::Char('q'));
    assert!(matches!(
        deck.modal,
        Some(Modal::Confirm { yes: false, .. })
    ));
    press(&mut deck, Key::Enter);
    assert!(!deck.close);
}
#[test]
fn object_fifty_survives_navigation() {
    let db = fixture(90);
    let mut deck = dashboard(&db);
    shortcut(&mut deck, 'k');
    input(&mut deck, "合成");
    for _ in 0..49 {
        press(&mut deck, Key::Down)
    }
    let id = deck.id().to_owned();
    press(&mut deck, Key::Enter);
    press(&mut deck, Key::Esc);
    assert_eq!(deck.view.query, "合成");
    assert_eq!(deck.id(), id);
    assert_eq!(deck.view.pos, 49);
}

fn click_hit(deck: &mut Deck, hit: Hit) {
    render(deck, 136, 31);
    let rect = deck
        .hits
        .iter()
        .find(|(_, h)| *h == hit)
        .map(|(r, _)| *r)
        .unwrap_or_else(|| panic!("找不到 {hit:?}"));
    click(deck, rect.x, rect.y);
}
fn confirm_choice(deck: &mut Deck, mouse: bool) {
    assert!(matches!(
        deck.modal,
        Some(Modal::Confirm { yes: false, .. })
    ));
    render(deck, 136, 31);
    if mouse {
        let rect = deck.choices.iter().find(|(_, i)| *i == 1).unwrap().0;
        click(deck, rect.x, rect.y);
    } else {
        press(deck, Key::Right);
        press(deck, Key::Enter);
    }
}

#[test]
fn search_separates_editions_and_proposed_materials() -> Result<()> {
    let (db, _files, id, _) = crate::materials::tests::file_batch()?;
    let mut deck = dashboard(&db);
    deck.find("星桥挑战赛".into(), false)?;
    for (w, h) in SIZES {
        let screen = render(&mut deck, w, h);
        assert!(screen.contains("奖项  2024  星桥挑战赛"));
        assert!(screen.contains("奖项  2025  星桥挑战赛"));
        assert!(screen.contains("材料  2025  星桥挑战赛"));
        snapshot(&format!("search-editions-{w}x{h}"), &screen);
    }
    deck.find("SB25".into(), false)?;
    assert_eq!(deck.id(), id);
    let screen = render(&mut deck, 136, 31);
    assert!(screen.contains("2025  SB25"));
    let old = ws::find(&db, "type:award year:2024", false)?;
    assert_eq!(old.len(), 1);
    assert_eq!(old[0]["event_year"], "2024");
    let new = ws::find(&db, "type:award year:2025", false)?;
    assert_eq!(new.len(), 2);
    assert_eq!(new[1]["source_year"], "2025");
    assert_eq!(ws::stats(&db)?[3], 0);
    Ok(())
}

#[test]
fn certificates_search_review_return_export_undo() -> Result<()> {
    use archive::Op;
    for mouse in [false, true] {
        let (db, temp, id, _) = crate::materials::tests::file_batch()?;
        let mut deck = dashboard(&db);
        shortcut(&mut deck, 'k');
        input(&mut deck, if mouse { "国奖" } else { "SB25" });
        assert_eq!(deck.view.page, Page::Search);
        let case = deck
            .view
            .rows
            .iter()
            .position(|x| x["case"] == 1)
            .context("未找到公示")?;
        if mouse {
            for _ in 0..2 {
                click_hit(&mut deck, Hit::Select(Zone::Main, case))
            }
        } else {
            for _ in 0..case {
                press(&mut deck, Key::Down)
            }
            press(&mut deck, Key::Enter);
        }
        assert_eq!(deck.view.page, Page::Review);
        assert_eq!(deck.view.detail["subject"], id);
        assert!(deck.view.shelf.marks.is_empty());
        for n in 0..2 {
            if mouse {
                click_hit(&mut deck, Hit::Act(Action::Archive(Op::Toggle(n))));
            } else {
                if n > 0 {
                    press(&mut deck, Key::Down)
                }
                press(&mut deck, Key::Char(' '));
            }
        }
        for (w, h) in [(80, 24), (112, 30), (136, 31), (144, 42), (180, 55)] {
            let rendered = render(&mut deck, w, h);
            assert!(rendered.contains("原件改动 0") && rendered.contains("一等奖"));
            snapshot(&format!("evidence-{w}x{h}"), &rendered);
        }
        if mouse {
            click_hit(&mut deck, Hit::Act(Action::Archive(Op::Choose(0))))
        } else {
            press(&mut deck, Key::Char('o'));
            press(&mut deck, Key::Enter);
        }
        assert_eq!(deck.view.page, Page::Detail);
        assert!(render(&mut deck, 136, 31).contains("公示.txt"));
        press(&mut deck, Key::Esc);
        assert_eq!(deck.view.shelf.marks.len(), 2);
        if mouse {
            click_hit(&mut deck, Hit::Act(Action::Archive(Op::Preview)))
        } else {
            press(&mut deck, Key::Enter)
        }
        assert_eq!(ws::stats(&db)?[3], 0);
        confirm_choice(&mut deck, mouse);
        assert_eq!(deck.view.page, Page::Museum);
        assert_eq!(deck.id(), id);
        assert_eq!(deck.current()["originals"], 3);
        assert_eq!(deck.stats[3], 1);
        for (w, h) in [(80, 24), (112, 30), (136, 31), (144, 42), (180, 55)] {
            let rendered = render(&mut deck, w, h);
            assert!(rendered.contains("2025") && rendered.contains("2024"));
            snapshot(&format!("wall-{w}x{h}"), &rendered);
        }
        press(&mut deck, Key::Enter);
        assert!(render(&mut deck, 136, 31).contains("国家级"));
        press(&mut deck, Key::Esc);
        press(&mut deck, Key::Char('d'));
        if mouse {
            click_hit(&mut deck, Hit::Act(Action::Archive(Op::Materials)))
        } else {
            press(&mut deck, Key::Char('w'))
        }
        confirm_choice(&mut deck, mouse);
        let dest = temp.path().join("证书.md");
        input(&mut deck, dest.to_str().unwrap());
        assert!(!dest.exists());
        confirm_choice(&mut deck, mouse);
        assert_eq!(
            fs::read_to_string(dest)?,
            crate::materials::export_text(&db)?
        );
        press(&mut deck, Key::Char('z'));
        confirm_choice(&mut deck, mouse);
        assert_eq!(deck.stats[3], 0);
        for name in ["001.bmp", "copy.bmp"] {
            assert_eq!(
                fs::read(temp.path().join("Documents").join(name))?,
                b"BM\x00\x00example"
            );
        }
    }
    Ok(())
}

#[test]
fn library_same_content_different_paths_and_persistent_focus() -> Result<()> {
    let (db, _tmp, _id, _) = crate::materials::tests::file_batch()?;
    let mut deck = dashboard(&db);
    deck.navigate(Page::Library)?;
    let screen = render(&mut deck, 136, 31);
    snapshot("library-paths", &screen);
    assert!(screen.contains("同内容") && screen.contains("001.bmp"));
    let id = deck.id().to_owned();
    press(&mut deck, Key::Down);
    assert_eq!(deck.id(), id);
    assert!(field(deck.current(), "path").ends_with("copy.bmp"));
    press(&mut deck, Key::Char(']'));
    press(&mut deck, Key::Esc);
    assert_eq!(deck.id(), id);
    assert!(field(deck.current(), "path").ends_with("copy.bmp"));
    press(&mut deck, Key::Char('f'));
    press(&mut deck, Key::Enter);
    assert!(field(deck.current(), "path").ends_with("001.bmp"));
    assert!(deck.current()["file_id"].is_string());
    Ok(())
}

#[test]
fn research_home_compare_draft_and_resume() -> Result<()> {
    use recall::{Input, Op};
    for mouse in [false, true] {
        let (db, _dir, id) = crate::memory::tests::lab()?;
        let mut deck = dashboard(&db);
        let home = render(&mut deck, 136, 31);
        assert!(home.contains("同类设备出现，带宽未知"));
        if mouse {
            for _ in 0..2 {
                click_hit(&mut deck, Hit::Select(Zone::Feed, 0));
            }
        } else {
            press(&mut deck, Key::Tab);
            press(&mut deck, Key::Tab);
            press(&mut deck, Key::Enter);
        }
        assert_eq!(deck.view.page, Page::Research);
        let t = render(&mut deck, 136, 31);
        assert!(t.contains("示波器 1 台") && t.contains("第一次尝试") && t.contains("带宽未知"));
        for (w, h) in [(80, 24), (112, 30), (136, 31), (144, 42), (180, 55)] {
            snapshot(&format!("comparison-{w}x{h}"), &render(&mut deck, w, h));
        }
        if mouse {
            click_hit(&mut deck, Hit::Act(Action::Recall(Op::Source)))
        } else {
            press(&mut deck, Key::Char('f'))
        }
        assert_eq!(deck.view.page, Page::Detail);
        press(&mut deck, Key::Esc);
        if mouse {
            click_hit(
                &mut deck,
                Hit::Act(Action::Recall(Op::Form(Input::Attempt))),
            )
        } else {
            press(&mut deck, Key::Char('b'))
        }
        let body = "先核对型号和带宽";
        deck.handle(Event::Paste(body.into()))?;
        press(&mut deck, Key::Esc);
        press(&mut deck, Key::Down);
        press(&mut deck, Key::Enter);
        assert_eq!(deck.current()["draft"], body);
        assert_eq!(deck.current()["tries"], 1);
        press(&mut deck, Key::Char('b'));
        if mouse {
            render(&mut deck, 136, 31);
            let r = deck.form_keys[0];
            click(&mut deck, r.x, r.y);
        } else {
            press(&mut deck, Key::Enter)
        }
        assert_eq!(deck.current()["previous"], body);
        assert_eq!(deck.current()["status"], "paused");
        drop(deck);
        files::scan(&db, &AtomicBool::new(false), |_| {})?;
        let mut reopened = dashboard(&db);
        assert_eq!(reopened.id(), id);
        assert!(!reopened.events.iter().any(|r| r["source"] == "REVISIT"));
        press(&mut reopened, Key::Enter);
        assert_eq!(reopened.view.page, Page::Research);
        assert_eq!(reopened.current()["previous"], body);
        assert_eq!(array(&reopened.view.detail, "attempts").len(), 2);
    }
    Ok(())
}

#[test]
fn memory_edges_back_and_precision() -> Result<()> {
    let db = fixture(0);
    let note = ws::capture(&db, "复测是否可行？", "", "")?;
    let mut deck = dashboard(&db);
    deck.navigate(Page::Palace)?;
    assert_eq!(deck.id(), note);
    press(&mut deck, Key::Char('b'));
    press(&mut deck, Key::Enter);
    assert_eq!(deck.view.page, Page::Research);
    let id = deck.id().to_owned();
    for x in 0..11 {
        let next = crate::memory::promote(&db, "", &format!("关联问题 {x}"))?;
        crate::memory::add_link(&db, &id, &next, "启发", "同一原型")?;
    }
    press(&mut deck, Key::Esc);
    assert_eq!(deck.id(), note);
    press(&mut deck, Key::Enter);
    assert_eq!(deck.id(), id);
    assert!(render(&mut deck, 136, 31).contains("其余"));
    for _ in 0..9 {
        press(&mut deck, Key::Down)
    }
    let edge = deck.view.docs[9]["id"].clone();
    snapshot("palace-edges", &render(&mut deck, 136, 31));
    press(&mut deck, Key::Enter);
    assert_eq!(edge, deck.id());
    press(&mut deck, Key::Esc);
    assert_eq!(deck.id(), id);
    assert_eq!(deck.view.side, 9);
    press(&mut deck, Key::F(2));
    press(&mut deck, Key::Down);
    press(&mut deck, Key::Down);
    press(&mut deck, Key::Enter);
    assert_eq!(deck.view.page, Page::Timeline);
    assert_eq!(deck.id(), id);
    let uid = deck.current()["uid"].clone();
    for _ in 0..2 {
        press(&mut deck, Key::Char(']'))
    }
    assert_eq!(deck.current()["uid"], uid);
    snapshot("time-days", &render(&mut deck, 136, 31));
    press(&mut deck, Key::Char('y'));
    assert!(render(&mut deck, 136, 31).contains("年鉴"));
    press(&mut deck, Key::Esc);
    assert_eq!(deck.current()["uid"], uid);
    press(&mut deck, Key::Esc);
    assert_eq!(deck.id(), id);
    assert_eq!(deck.view.page, Page::Palace);
    assert_eq!(deck.view.side, 9);
    Ok(())
}

#[test]
fn managed_job_from_project_to_log_and_back() -> Result<()> {
    use control::Op;
    for mouse in [false, true] {
        let (db, _dir, s) = crate::tasks::tests::fixture()?;
        let p = crate::tasks::review(&db, &s)?;
        fs::write(p.work.join("gentle"), "test only")?;
        crate::tasks::save(&db, &p)?;
        let mut deck = dashboard(&db);
        press(&mut deck, Key::Enter);
        assert_eq!(deck.view.page, Page::Projects);
        if mouse {
            click_hit(&mut deck, Hit::Select(Zone::Main, 4));
        } else {
            for _ in 0..4 {
                press(&mut deck, Key::Right)
            }
            press(&mut deck, Key::Enter);
        }
        for _ in 0..2 {
            press(&mut deck, Key::Enter);
        }
        assert_eq!(deck.control.runner.busy(), 0);
        assert!(matches!(
            deck.modal,
            Some(Modal::Confirm { yes: false, .. })
        ));
        press(&mut deck, Key::Enter);
        assert!(crate::tasks::history(&db)?.is_empty());
        deck.manage(Op::Jobs)?;
        press(&mut deck, Key::Enter);
        press(&mut deck, Key::Enter);
        confirm_choice(&mut deck, mouse);
        assert_eq!(deck.view.page, Page::Monitor);
        assert_eq!(deck.control.runner.launching(), 1);
        assert_eq!(deck.control.runner.busy(), 1);
        assert_eq!(crate::tasks::history(&db)?[0]["state"], "starting");
        press(&mut deck, Key::Char('q'));
        assert!(!deck.close && deck.modal.is_none());
        press(&mut deck, Key::Char('?'));
        assert!(
            matches!(&deck.old.overlay, Overlay::Sheet(sheet) if sheet.title==deck.old.look.t("操作帮助","Help"))
        );
        press(&mut deck, Key::Esc);
        assert!(matches!(deck.old.overlay, Overlay::None));
        assert_eq!(deck.view.page, Page::Monitor);
        let launch = Instant::now();
        while deck.control.runner.starting().next().is_some() {
            assert!(launch.elapsed().as_secs() < 180);
            thread::sleep(Duration::from_millis(100));
            deck.tick()?;
        }
        let start = Instant::now();
        while !render(&mut deck, 136, 31).contains("OLY-RUN-READY") {
            assert!(start.elapsed().as_secs() < 10);
            thread::sleep(Duration::from_millis(100));
            deck.tick()?;
        }
        for (w, h) in SIZES {
            let text = render(&mut deck, w, h);
            assert!(text.contains("确定身份"));
            assert!(!text.contains("only-synthetic"));
        }
        assert_eq!(deck.control.runner.busy(), 1);
        press(&mut deck, Key::Char(' '));
        press(&mut deck, Key::Char('/'));
        input(&mut deck, "RUN-READY");
        let view = render(&mut deck, 136, 31);
        assert!(view.contains("已暂停"));
        assert!(view.contains("OLY-RUN-READY"));
        assert!(!view.contains("[已遮盖]"));
        press(&mut deck, Key::Char(']'));
        assert!(render(&mut deck, 136, 31).contains("采样 02"));
        press(&mut deck, Key::Esc);
        for key in ['w', 'b', 'e', 'b'] {
            press(&mut deck, Key::Char(key));
        }
        let log = render(&mut deck, 136, 31);
        assert!(
            log.contains("ERROR: 超量程")
                && log.contains("采样 03")
                && !log.contains("only-synthetic")
        );
        snapshot("log-jumps", &log);
        let error = deck.view.scroll;
        press(&mut deck, Key::Char('['));
        assert_eq!(deck.view.scroll + 2, error);
        press(&mut deck, Key::Char(']'));
        assert_eq!(deck.view.scroll, error);
        press(&mut deck, Key::Esc);
        assert!(render(&mut deck, 136, 31).contains("确定身份"));
        press(&mut deck, Key::Esc);
        assert!(render(&mut deck, 136, 31).contains("确定身份"));
        press(&mut deck, Key::Char('q'));
        press(&mut deck, Key::Enter);
        assert!(!deck.close);
        assert_eq!(deck.control.runner.busy(), 1);
        press(&mut deck, Key::Char('q'));
        confirm_choice(&mut deck, mouse);
        let until = Instant::now();
        while !deck.close {
            assert!(until.elapsed().as_secs() < 9);
            thread::sleep(Duration::from_millis(90));
            deck.tick()?;
        }
        assert_eq!(crate::tasks::history(&db)?[0]["state"], "stopped");
        let next = dashboard(&db);
        assert_eq!(next.control.runner.busy(), 0);
        assert_eq!(field(next.current(), "status"), "active");
    }
    Ok(())
}

#[test]
fn stable_process_selection_and_readonly() -> Result<()> {
    let db = fixture(1);
    let mut deck = dashboard(&db);
    deck.navigate(Page::Monitor)?;
    let a = json!({"pid":17,"started":5,"title":"alpha","cpu_percent":60});
    let b = json!({"pid":10,"started":1,"title":"beta","cpu_percent":30});
    let c = json!({"pid":22,"started":8,"title":"gamma","cpu_percent":10});
    deck.pulse.latest.sample = json!({"rows":[a,b,c]});
    deck.manage(control::Op::Group(2))?;
    press(&mut deck, Key::Down);
    let sel = deck.id().to_string();
    deck.pulse.latest.sample = json!({"rows":[c,b,a]});
    deck.monitor_tick()?;
    assert_eq!(deck.id(), sel);
    assert_eq!(deck.view.rows[0]["title"], "alpha");
    assert_eq!(deck.view.pos, 1);
    assert!(deck.manage(control::Op::Stop).is_err());
    assert!(deck
        .monitor_menu()
        .iter()
        .all(|item| item.1 != Action::Manage(control::Op::Stop)));
    let mut new = b.clone();
    new["started"] = json!(200);
    deck.pulse.latest.sample = json!({"rows":[c,new,a]});
    deck.monitor_tick()?;
    assert_ne!(deck.id(), sel);
    for (w, h) in SIZES {
        let text = render(&mut deck, w, h);
        assert!(text.contains("只读"));
        snapshot(&format!("processes-{w}x{h}"), &text);
    }
    Ok(())
}

#[test]
fn grouped_projects_use_explicit_status_and_keep_the_anchor() -> Result<()> {
    let db = fixture(6);
    ws::configure(&db, "proj0", "pinned", "1")?;
    let mut deck = dashboard(&db);
    deck.project_page("proj3")?;
    deck.manage(control::Op::Status("paused"))?;
    confirm_choice(&mut deck, false);
    assert_eq!(deck.id(), "proj3");
    assert_eq!(deck.view.groups.counts, [1, 4, 1, 0, 0]);
    click_hit(&mut deck, Hit::Act(Action::Fold(1)));
    assert_eq!(deck.id(), "proj3");
    assert_eq!(deck.view.rows.len(), 2);
    deck.manage(control::Op::Status("archived"))?;
    confirm_choice(&mut deck, true);
    assert_eq!(deck.view.groups.counts, [1, 4, 0, 0, 1]);
    deck.direct(Action::Fold(0))?;
    deck.direct(Action::Fold(4))?;
    assert!(deck.view.rows.is_empty());
    press(&mut deck, Key::Enter);
    assert_eq!(deck.view.rows.len(), 6);
    assert!(ws::projects(&db, false)?.iter().all(|p| p["id"] != "proj3"));
    assert!(crate::tasks::history(&db)?.is_empty());
    Ok(())
}

#[test]
fn zero_results_keep_context_and_do_not_change_file_access() -> Result<()> {
    let db = fixture(5);
    let mut d = dashboard(&db);
    shortcut(&mut d, 'k');
    input(&mut d, "合成 type:award");
    assert!(d.view.rows.is_empty());
    assert!(render(&mut d, 80, 24).contains("去掉筛选条件"));
    press(&mut d, Key::Enter);
    assert_eq!(d.view.rows.len(), 5);
    assert_eq!(d.view.query, "合成");
    press(&mut d, Key::Esc);
    assert_eq!(d.view.query, "合成 type:award");
    click_hit(&mut d, Hit::Act(Action::Coverage));
    assert!(matches!(d.old.overlay, Overlay::Sheet(_)));
    press(&mut d, Key::Esc);
    press(&mut d, Key::End);
    press(&mut d, Key::Enter);
    press(&mut d, Key::Enter);
    assert_eq!(d.view.page, Page::Research);
    assert_eq!(field(d.current(), "title"), "合成 type:award");
    assert!(!db
        .prepare("SELECT 1 FROM roots UNION ALL SELECT 1 FROM inventory_sources")?
        .exists([])?);
    Ok(())
}

#[test]
fn palette_accepts_local_terms_and_both_languages() -> Result<()> {
    let db = fixture(1);
    db.execute("INSERT INTO keywords VALUES('灵感','速记')", [])?;
    let mut d = dashboard(&db);
    for query in ["灵感", "Quick note"] {
        shortcut(&mut d, 'p');
        input(&mut d, query);
        assert!(matches!(
            d.modal,
            Some(Modal::Form {
                prompt: Prompt::Note,
                ..
            })
        ));
        press(&mut d, Key::Esc);
    }
    shortcut(&mut d, 'p');
    input(&mut d, "search workspace");
    assert!(matches!(
        d.modal,
        Some(Modal::Form {
            prompt: Prompt::Query,
            ..
        })
    ));
    press(&mut d, Key::Esc);
    d.old.look = Look::new(false, true);
    shortcut(&mut d, 'p');
    input(&mut d, "图书馆");
    assert_eq!(d.view.page, Page::Library);
    Ok(())
}

#[test]
fn mixed_search_aliases_unrecognized_filters_and_exact_file_names() -> Result<()> {
    let db = fixture(2);
    db.execute_batch(
        "INSERT INTO aliases VALUES('proj0','B410');
        INSERT INTO keywords VALUES('硅片','合成项目01');
        INSERT INTO records(id,title,kind) VALUES('key','外部:Q7','note'),('a','国奖名册','note');",
    )?;
    assert_eq!(ws::find(&db, "硅片", false)?[0]["id"], "proj1");
    assert_eq!(ws::find(&db, "合成 B410", false)?[0]["id"], "proj0");
    assert_eq!(ws::find(&db, "国奖", false)?[0]["id"], "a");
    let mut d = dashboard(&db);
    d.find("外部:Q7".into(), false)?;
    assert_eq!(d.id(), "key");
    assert!(d.old.message.contains("按原文"));
    assert_eq!(
        ws::without_filter("a type:idea xx:y year:2025", Some(1)),
        "a xx:y year:2025"
    );
    Ok(())
}

#[test]
fn evidence_view_and_timeline_return_to_filtered_row_fifty() -> Result<()> {
    let db = fixture(0);
    for n in 0..85 {
        let id = format!("work{n:03}");
        db.execute(
            "INSERT INTO records(id,title,kind) VALUES(?1,'样本 '||?1,'idea')",
            [&id],
        )?;
        db.execute("INSERT INTO events(id,record_id,kind,date_value,precision) VALUES(?1,?1,'idea','2025','year')",[&id])?;
        db.execute(
            "INSERT INTO evidence(id,record_id,field,value,locator,review_state)
            VALUES(?1,?1,'source','校对样本','通知 第 3 行','verified')",
            [&id],
        )?;
    }
    let mut d = dashboard(&db);
    let query = "type:idea year:2025 样本";
    shortcut(&mut d, 'k');
    input(&mut d, query);
    for _ in 0..49 {
        press(&mut d, Key::Down);
    }
    let id = d.id().to_owned();
    let before = render(&mut d, 112, 30);
    let active = before.lines().position(|l| l.contains(&id)).unwrap();
    press(&mut d, Key::Enter);
    assert_eq!(d.view.page, Page::Detail);
    assert!(render(&mut d, 112, 30).contains("第 3 行"));
    for (n, page) in [(0, Page::Library), (2, Page::Timeline)] {
        press(&mut d, Key::F(2));
        for _ in 0..n {
            press(&mut d, Key::Down);
        }
        press(&mut d, Key::Enter);
        assert_eq!(d.view.page, page);
        assert_eq!(d.id(), id);
        press(&mut d, Key::Esc);
        assert_eq!(d.view.page, Page::Detail);
        assert_eq!(d.id(), id);
    }
    press(&mut d, Key::Esc);
    assert_eq!(d.view.page, Page::Search);
    assert_eq!(d.view.zone, Zone::Main);
    assert_eq!(d.view.query, query);
    assert!(!d.view.files_only);
    assert_eq!(d.view.pos, 49);
    assert_eq!(d.id(), id);
    let after = render(&mut d, 112, 30);
    assert_eq!(after.lines().position(|l| l.contains(&id)), Some(active));
    snapshot("ui04-results-112x30", &after);
    Ok(())
}

#[test]
fn visiting_the_research_list_does_not_replace_a_stop() -> Result<()> {
    let db = fixture(2);
    db.execute(
        "INSERT INTO records(id,title,kind) VALUES('q','示波器','question')",
        [],
    )?;
    ws::remember(&db, "proj1", "project", "", "OPEN")?;
    let mut d = dashboard(&db);
    d.navigate(Page::Research)?;
    assert_eq!(ws::last(&db)?.as_deref(), Some("proj1"));
    Ok(())
}

fn click_word(d: &mut Deck<'_>, word: &str, w: u16, h: u16) {
    let s = render(d, w, h);
    let (y, x) = s
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.contains('─'))
        .find_map(|(i, row)| row.find(word).map(|pos| (i, row[..pos].width())))
        .unwrap_or_else(|| panic!("找不到 {word}"));
    click(d, x as u16, y as u16);
}

#[test]
fn dialog_mouse_uses_the_same_visible_controls_as_the_keyboard() -> Result<()> {
    for (w, h) in [(80, 24), (136, 31)] {
        let db = fixture(3);
        let mut d = dashboard(&db);
        click_word(&mut d, "查找", w, h);
        d.handle(Event::Paste("合成项目02".into()))?;
        click_word(&mut d, "查找 ", w, h);
        assert_eq!(d.id(), "proj2");
        click_word(&mut d, "返回", w, h);
        assert_eq!(d.view.page, Page::Home);
        press(&mut d, Key::Char('r'));
        let form = render(&mut d, w, h);
        assert!(!form.lines().last().unwrap().contains("查找"));
        click_word(&mut d, "取消", w, h);
        assert!(matches!(d.old.overlay, Overlay::None));
        let root = tempfile::tempdir()?;
        let assets = root.path().join("测试文件");
        fs::create_dir(&assets)?;
        let src = assets.join("原始.txt");
        fs::write(&src, "保持原件")?;
        let index = files::add_root(&db, &assets, None)?;
        let prefix: String = field(&index, "path").chars().take(20).collect();
        d.direct(Action::RemoveIndex)?;
        click_word(&mut d, &prefix, w, h);
        click_word(&mut d, "取消", w, h);
        assert!(db.prepare("SELECT 1 FROM roots")?.exists([])?);
        d.direct(Action::RemoveIndex)?;
        click_word(&mut d, &prefix, w, h);
        click_word(&mut d, " 移除索引 ", w, h);
        assert!(!db.prepare("SELECT 1 FROM roots")?.exists([])?);
        assert_eq!(fs::read_to_string(src)?, "保持原件");
    }
    Ok(())
}

#[test]
fn file_desk_has_a_quiet_footer_and_captures_the_selected_path() -> Result<()> {
    let db = fixture(3);
    db.execute_batch(
        "INSERT INTO inventory_sources(path) VALUES('fixture');
        INSERT INTO inventory_directories(id,source_id,path) VALUES(1,1,'fixture');
        INSERT INTO inventory_items(directory_id,title,size,modified_ns) VALUES
        (1,'复测记录.txt',3,1200),(1,'基线.txt',4,1500);
        INSERT INTO inventory_recent(item_id,change) VALUES(1,'added'),(2,'modified');",
    )?;
    let mut d = dashboard(&db);
    press(&mut d, Key::F(6));
    for (w, h) in SIZES {
        let frame = render(&mut d, w, h);
        assert_eq!(
            frame
                .lines()
                .last()
                .unwrap()
                .split_whitespace()
                .collect::<Vec<_>>(),
            ["/", "查找", "?", "帮助"]
        );
        snapshot(&format!("since-{w}x{h}"), &frame);
    }
    click_hit(&mut d, Hit::ToolRow(1));
    let desk = d.old.desk.as_ref().unwrap();
    assert_eq!(desk.position(), (1, 2));
    let wanted = field(desk.current().unwrap(), "path").to_owned();
    assert!(wanted.ends_with("复测记录.txt"));
    shortcut(&mut d, 'n');
    let frame = render(&mut d, 136, 31);
    assert!(frame.contains("复测记录.txt"));
    assert!(frame.lines().last().unwrap().trim().is_empty());
    input(&mut d, "复测从这个位置继续");
    let (id, anchor): (Option<String>, String) =
        db.query_row("SELECT source_id,anchor FROM captures", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    assert_eq!(id, None);
    assert_eq!(anchor, wanted);
    assert_eq!(d.old.desk.as_ref().unwrap().position(), (1, 2));
    click_hit(&mut d, Hit::Press(Key::Char('4')));
    assert_eq!(
        d.old.desk.as_ref().unwrap().page,
        super::super::desk::Page::Revisit
    );
    Ok(())
}

#[test]
fn git_heads_arrive_before_status_and_never_report_clean() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = Connection::open(temp.path().join("synthetic.sqlite"))?;
    db::migrate(&db)?;
    db.execute("INSERT INTO settings VALUES('mode','local')", [])?;
    for id in ["allowed", "private"] {
        let path = temp.path().join(id);
        fs::create_dir_all(path.join(".git/refs/heads"))?;
        fs::write(path.join(".git/HEAD"), format!("ref: refs/heads/{id}\n"))?;
        db.execute(
            "INSERT INTO records(id,kind,title) VALUES(?1,'project',?1)",
            [id],
        )?;
        db.execute(
            "INSERT INTO project_paths VALUES(?1,?2,1)",
            [id, path.to_str().unwrap()],
        )?;
    }
    ws::configure(&db, "allowed", "git_enabled", "1")?;
    let (tx, rx) = std::sync::mpsc::channel();
    let snapshot = monitor::approved_repositories(&db, &AtomicBool::new(false), Some(&tx))?;
    let mut rows = Vec::new();
    let head = rx.try_recv()?;
    assert_eq!(head["branch"], "allowed");
    assert!(head["modified"].is_null());
    assert!(merge_git(&mut rows, head.clone()));
    let mut prior = head.clone();
    prior["state"] = json!("ready");
    prior["cached"] = json!(true);
    prior["untracked"] = json!(2);
    assert!(merge_git(&mut rows, prior));
    assert!(!merge_git(&mut rows, head));
    assert_eq!(rows[0]["untracked"], 2);
    assert!(merge_git(&mut rows, rx.try_recv()?));
    assert_eq!(rows[0]["state"], "unavailable");
    assert!(rx.try_recv().is_err());
    assert_eq!(snapshot["rows"], json!(rows));
    Ok(())
}

#[test]
fn git_snapshots_need_current_permission_and_device_path() -> Result<()> {
    let db = fixture(2);
    db.execute("INSERT INTO project_paths VALUES('proj0','fixture',1)", [])?;
    let snap = json!({"updated_at":"2026-01-02T03:00:00Z","rows":[{"project_id":"proj0","path":"fixture","branch":"probe","state":"ready"}]});
    monitor::remember_repositories(&db, &snap)?;
    assert!(dashboard(&db).repository("proj0").is_null());
    ws::configure(&db, "proj0", "git_enabled", "1")?;
    monitor::remember_repositories(&db, &snap)?;
    let d = dashboard(&db);
    assert_eq!(d.repository("proj0")["branch"], "probe");
    assert!(d.repository("proj1").is_null());
    drop(d);
    ws::configure(&db, "proj0", "git_enabled", "0")?;
    monitor::remember_repositories(&db, &snap)?;
    assert!(!db.prepare("SELECT 1 FROM git_snapshot")?.exists([])?);
    assert!(
        monitor::approved_repositories(&db, &AtomicBool::new(false), None)?["rows"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    Ok(())
}

#[test]
fn parent_inventory_resumes_old_documents_and_does_not_steal_focus() -> Result<()> {
    let db = fixture(2);
    let root = std::path::PathBuf::from("area");
    let a = root.join("proj0");
    let b = a.join("child");
    let sibling = root.join("proj0-neighbor");
    db.execute(
        "INSERT INTO project_paths VALUES('proj0',?,0),('proj1',?,0)",
        [a.to_str(), b.to_str()],
    )?;
    db.execute("INSERT INTO inventory_sources(path) VALUES('area')", [])?;
    db.execute(
        "INSERT INTO inventory_directories(id,source_id,path) VALUES (1,1,?),(2,1,?),(3,1,?)",
        [a.to_str(), b.to_str(), sibling.to_str()],
    )?;
    for i in 0..184 {
        db.execute(
            "INSERT INTO inventory_items(directory_id,title,size,modified_ns) VALUES(1,?,1,?)",
            rusqlite::params![format!("信号{i}.txt"), i],
        )?;
    }
    db.execute_batch("INSERT INTO inventory_items(directory_id,title,size,modified_ns) VALUES(2,'子项目',1,2000),(3,'相邻项目',1,3000)")?;
    let anchor = a.join("信号0.txt").to_string_lossy().to_string();
    ws::remember(&db, "proj0", "project", &anchor, "OPEN")?;
    let mut d = dashboard(&db);
    press(&mut d, Key::Enter);
    assert_eq!(d.view.docs.len(), 150);
    assert!(d
        .view
        .docs
        .iter()
        .all(|r| field(r, "title").starts_with("信号")));
    assert_eq!(d.doc().unwrap()["path"], anchor);
    press(&mut d, Key::Home);
    press(&mut d, Key::Right);
    d.refresh()?;
    assert_eq!(d.view.side, 1);
    db.execute("DELETE FROM inventory_items WHERE title='信号0.txt'", [])?;
    d.refresh()?;
    press(&mut d, Key::Home);
    press(&mut d, Key::Enter);
    assert!(matches!(d.modal, Some(Modal::Menu { .. })));
    press(&mut d, Key::Down);
    press(&mut d, Key::Down);
    press(&mut d, Key::Enter);
    press(&mut d, Key::Enter);
    assert_eq!(d.doc().unwrap()["title"], "信号183.txt");
    assert_eq!(d.current()["anchor"], d.doc().unwrap()["path"]);
    let old = a.join("信号1.txt");
    let old = old.to_str().unwrap();
    let prior = d.current()["anchor"].clone();
    press(&mut d, Key::Char('/'));
    input(&mut d, "信号1.txt");
    press(&mut d, Key::Enter);
    assert_eq!(d.doc().unwrap()["path"], old);
    press(&mut d, Key::Char('w'));
    assert_eq!(d.current()["anchor"], prior);
    assert_eq!(ws::docs(&db, "proj0", "")?[0]["path"], old);
    db.execute("DELETE FROM inventory_sources", [])?;
    assert!(ws::docs(&db, "proj0", "")?.is_empty());
    Ok(())
}

#[test]
fn unlinked_resume_can_be_skipped_without_losing_other_history() -> Result<()> {
    let db = fixture(1);
    ws::remember(&db, "proj0", "project", "", "OPEN")?;
    db.execute(
        "INSERT INTO records(id,title,kind) VALUES('dropped','已撤回的材料','file')",
        [],
    )?;
    ws::remember(&db, "dropped", "file", "fixture", "OPEN")?;
    db.execute("DELETE FROM records WHERE id='dropped'", [])?;
    let mut d = dashboard(&db);
    assert_eq!(d.current()["title"], "已撤回的材料");
    press(&mut d, Key::Enter);
    assert!(matches!(d.modal, Some(Modal::Menu { .. })));
    press(&mut d, Key::Down);
    press(&mut d, Key::Down);
    press(&mut d, Key::Enter);
    assert_eq!(d.id(), "proj0");
    assert_eq!(ws::last(&db)?.as_deref(), Some("proj0"));
    Ok(())
}

#[test]
fn empty_busy_and_conflicting_sources_stay_quiet() -> Result<()> {
    let empty = fixture(0);
    let mut first = dashboard(&empty);
    let page = render(&mut first, 136, 31);
    snapshot("empty-home", &page);
    for action in ["登记第一个项目", "写一句想法", "打开演示"] {
        assert!(page.contains(action));
    }
    let (db, _temp, record, _) = crate::materials::tests::file_batch()?;
    db.execute_batch(
        "WITH RECURSIVE n(i) AS(VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<400)
        INSERT INTO suggestions(id,kind,title) SELECT 'draft:'||i,'reading','合成材料'||i FROM n;",
    )?;
    db.execute(
        "INSERT INTO evidence(id,record_id,field,value,review_state)
        VALUES('old-1',?1,'grade','二等奖','verified'),('old-2',?1,'grade','三等奖','verified')",
        [&record],
    )?;
    let mut d = dashboard(&db);
    for (w, h) in SIZES {
        let page = render(&mut d, w, h);
        for forbidden in [
            "新发现",
            "待整理",
            "待复核",
            "待核实",
            "待审核",
            "需确认",
            "合成材料",
        ] {
            assert!(!page.contains(forbidden), "{forbidden}");
        }
        snapshot(&format!("busy-home-{w}x{h}"), &page);
    }
    assert_eq!(
        db.query_row("SELECT count(*) FROM certified_works", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM suggestions", [], |r| r
            .get::<_, i64>(0))?,
        400
    );
    d.navigate(Page::Review)?;
    assert!(d.view.shelf.marks.is_empty());
    snapshot("conflict-review", &render(&mut d, 136, 31));
    assert_eq!(
        db.query_row("SELECT count(*) FROM material_changes", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[test]
fn home_groups_only_consecutive_opens_of_the_same_document() -> Result<()> {
    let db = fixture(2);
    let first = std::env::temp_dir().join("初测").join("01.txt");
    let other = std::env::temp_dir().join("复测").join("01.txt");
    let one = first.to_str().unwrap();
    let two = other.to_str().unwrap();
    for (id, path) in [
        ("proj0", one),
        ("proj1", one),
        ("proj1", two),
        ("proj1", one),
    ] {
        ws::remember(&db, id, "project", path, "OPEN")?;
    }
    ws::project_setting(&db, "proj1", "next_step", "核对测点", Some(one))?;
    for _ in 0..3 {
        ws::remember(&db, "proj1", "project", one, "OPEN")?;
    }
    let mut d = dashboard(&db);
    let home = render(&mut d, 136, 31);
    let feed = home.lines().skip(23).take(6).collect::<String>();
    assert!(feed.contains("核对测点") && feed.contains("合成项目00"));
    assert!(feed.contains("初测") && feed.contains("复测"));
    assert_eq!(d.events.len(), 6);
    assert_eq!(d.events[0]["seq"], 8);
    assert_eq!(d.events[1]["source"], "NEXT");
    assert_eq!(d.events[3]["anchor"], two);
    assert_eq!(d.events[4]["id"], "proj1");
    assert_eq!(d.events[5]["id"], "proj0");
    assert_eq!(crate::memory::timeline(&db, 2, "")?.len(), 8);
    snapshot("home-repeat-open-136x31", &home);
    Ok(())
}

#[test]
fn project_distinguishes_same_named_files_without_changing_their_anchors() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = files::normalized(tmp.path())?.join("回声");
    let first = root.join("初测").join("步骤.md");
    let other = root.join("复测").join("步骤.md");
    for p in [&first, &other] {
        fs::create_dir_all(p.parent().unwrap())?;
        fs::write(p, "核对读数")?;
    }
    fs::write(root.join("记录.md"), "保留原始读数")?;
    let db = fixture(0);
    let project = crate::register(&db, &root)?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    let id = field(&project, "id");
    for p in [&first, &other, &other] {
        ws::remember(&db, id, "project", p.to_str().unwrap(), "OPEN")?;
    }
    let mut d = dashboard(&db);
    assert_eq!(d.events.len(), 2);
    press(&mut d, Key::Enter);
    let page = render(&mut d, 136, 31);
    for p in [&first, &other] {
        assert!(page.contains(p.strip_prefix(&root)?.to_str().unwrap()));
    }
    assert_eq!(d.doc().unwrap()["path"], other.to_str().unwrap());
    assert_eq!(d.doc().unwrap()["title"], "步骤.md");
    press(&mut d, Key::Esc);
    press(&mut d, Key::Tab);
    press(&mut d, Key::Tab);
    press(&mut d, Key::Down);
    press(&mut d, Key::Enter);
    assert_eq!(d.doc().unwrap()["path"], first.to_str().unwrap());
    Ok(())
}

#[test]
fn activities_reopen_the_selected_document_and_keep_the_feed() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let base = files::normalized(tmp.path())?;
    let dir = base.join("回声");
    fs::create_dir(&dir)?;
    let one = dir.join("01.txt");
    let two = dir.join("02.txt");
    fs::write(&one, "初测")?;
    fs::write(&two, "复测")?;
    let db = fixture(0);
    let project = crate::register(&db, &dir)?;
    let id = field(&project, "id");
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    for path in [&one, &two] {
        ws::remember(&db, id, "project", path.to_str().unwrap(), "OPEN")?;
    }
    ws::project_setting(&db, id, "next_step", "复查读数", two.to_str())?;
    let mut d = dashboard(&db);
    let display = render(&mut d, 136, 31);
    let feed = display.lines().skip(22).take(8).collect::<String>();
    assert!(
        feed.contains("复查读数")
            && feed.contains("01.txt")
            && !feed.contains(base.to_str().unwrap())
    );
    for _ in 0..2 {
        press(&mut d, Key::Tab);
    }
    assert_eq!(d.view.zone, Zone::Feed);
    press(&mut d, Key::Down);
    press(&mut d, Key::Down);
    press(&mut d, Key::Enter);
    assert_eq!(d.doc().unwrap()["title"], "01.txt");
    ws::remember(&db, id, "project", one.to_str().unwrap(), "OPEN")?;
    d.refresh()?;
    press(&mut d, Key::Esc);
    assert_eq!(d.view.zone, Zone::Feed);
    assert_eq!(d.events[d.view.feed]["anchor"], one.to_str().unwrap());
    assert_eq!(d.events.len(), 3);
    press(&mut d, Key::Tab);
    assert_eq!(d.events.len(), 4);
    Ok(())
}

#[test]
fn project_workset_keeps_stop_and_pin_order() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("光路");
    fs::create_dir(&dir)?;
    for i in 1..=30 {
        fs::write(dir.join(format!("{i:02}.md")), format!("第{i}份记录"))?;
    }
    let db = fixture(0);
    crate::register(&db, &dir)?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    let mut d = dashboard(&db);
    press(&mut d, Key::Enter);
    let frame = render(&mut d, 136, 31);
    assert!(frame.contains("22.md") && !frame.contains("23.md"));
    assert!(frame
        .lines()
        .any(|l| l.contains("继续") && l.contains("更多")));
    for key in [Key::Down, Key::Enter, Key::Esc, Key::End, Key::Char('w')] {
        press(&mut d, key);
    }
    assert_eq!(d.doc().unwrap()["title"], "30.md");
    assert_eq!(d.view.side, project::BUTTONS);
    press(&mut d, Key::End);
    press(&mut d, Key::Char('w'));
    assert_eq!(d.view.side, project::BUTTONS + 1);
    press(&mut d, Key::Char('['));
    assert_eq!(d.view.side, project::BUTTONS);
    assert_eq!(d.doc().unwrap()["title"], "29.md");
    let other = tmp.path().join("另一项");
    fs::create_dir(&other)?;
    crate::register(&db, &other)?;
    d.refresh()?;
    for key in [Key::Char('1'), Key::Down, Key::Up, Key::Enter] {
        press(&mut d, key);
    }
    assert_eq!(d.doc().unwrap()["title"], "29.md");
    assert!(field(d.current(), "anchor").ends_with("01.md"));
    for (w, h) in SIZES.into_iter().chain([(45, 18), (22, 9)]) {
        let frame = render(&mut d, w, h);
        assert!(frame.contains("29.md"), "{w} {h} {frame}");
        snapshot(&format!("workset-{w}x{h}"), &frame);
    }
    let mut next = dashboard(&db);
    press(&mut next, Key::Enter);
    assert_eq!(next.view.docs[0]["title"], "29.md");
    assert_eq!(next.view.docs[1]["title"], "30.md");
    assert_eq!(next.view.docs.len(), 30);
    assert_eq!(next.doc().unwrap()["title"], "01.md");
    press(&mut next, Key::Up);
    press(&mut next, Key::Char('w'));
    assert_eq!(next.doc().unwrap()["title"], "30.md");
    assert!(next.doc().unwrap()["favorite"].is_null());
    assert_eq!(next.view.docs[0]["title"], "29.md");
    assert_eq!(
        ws::events(&db)?
            .iter()
            .filter(|x| x["source"] == "OPEN")
            .count(),
        1
    );
    Ok(())
}

#[test]
fn two_projects_resume_each_document_without_launching_anything() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = fixture(0);
    let mut ids = vec![];
    for name in ["原型", "测量"] {
        let root = dir.path().join(name);
        fs::create_dir(&root)?;
        fs::write(
            root.join("步骤.md"),
            (0..90)
                .map(|i| format!("{name} 第{i}步\n"))
                .collect::<String>(),
        )?;
        let p = crate::register(&db, &root)?;
        ids.push(field(&p, "id").to_string());
    }
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    let mut d = dashboard(&db);
    for (i, id) in ids.iter().enumerate() {
        d.project_page(id)?;
        press(&mut d, Key::Down);
        press(&mut d, Key::Char('w'));
        press(&mut d, Key::Enter);
        for _ in 0..(i + 1) * 5 {
            press(&mut d, Key::Down);
        }
        render(&mut d, 136, 31);
        press(&mut d, Key::Esc);
    }
    drop(d);
    let mut d = dashboard(&db);
    for i in [0, 1, 0, 1] {
        press(&mut d, Key::Char('h'));
        assert_eq!(d.view.page, Page::Detail);
        assert_eq!(d.current()["project"], ids[i]);
        assert_eq!(d.view.body_scroll, (i + 1) * 5);
        assert_eq!(d.stack.len(), 2);
        assert_eq!(d.control.runner.busy(), 0);
    }
    press(&mut d, Key::Esc);
    fs::write(dir.path().join("原型").join("步骤.md"), "替换后的版本")?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    press(&mut d, Key::Char('h'));
    assert_eq!(d.view.body_scroll, 0);
    assert_eq!(d.current()["snippet"], "替换后的版本");
    d.direct(Action::ConfirmClear)?;
    assert_eq!(
        db.query_row("SELECT count(*) FROM reading_positions", [], |r| r
            .get::<_, usize>(0))?,
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM project_favorites", [], |r| r
            .get::<_, usize>(0))?,
        2
    );
    assert!(ws::workset::previous(&db, "")?.is_none());
    Ok(())
}

#[test]
fn indexed_context_keeps_real_line_and_separate_copies() -> Result<()> {
    let (db, tmp, _, plan) = crate::materials::tests::file_batch()?;
    let mut deck = dashboard(&db);
    deck.find("SB25".into(), false)?;
    let case = deck.view.rows.iter().position(|r| r["case"] == 1).unwrap();
    deck.view.pos = case;
    deck.select_result()?;
    let data = &deck.view.preview.data;
    assert_eq!(data.hit, Some(2));
    assert_eq!(data.paths.len(), 3);
    assert_eq!(data.lines[0], "获奖结果");
    assert!(data.lines[2].contains("SB25"));
    let frame = render(&mut deck, 136, 31);
    assert!(frame.contains("第 3 行") && frame.contains("copy.bmp"));
    assert!(!frame.contains(&tmp.path().display().to_string()));
    snapshot("source-context", &frame);
    press(&mut deck, Key::Char('d'));
    let mut originals = vec![];
    for _ in 0..3 {
        let p = &deck.view.preview;
        let file = &p.data.paths[p.index];
        originals.push(field(file, "path").to_owned());
        let _ = files::attached_path(&db, field(file, "file_id"), false, field(file, "path"))?;
        press(&mut deck, Key::Down);
    }
    originals.dedup();
    assert_eq!(originals.len(), 3);
    press(&mut deck, Key::Esc);
    assert_eq!(deck.view.page, Page::Search);
    assert_eq!(deck.view.zone, Zone::Main);
    assert_eq!(deck.view.pos, case);
    assert!(ws::last(&db)?.is_none());
    db.execute(
        "UPDATE files SET body='变更' WHERE id=?",
        [field(&plan, "source")],
    )?;
    deck.select_result()?;
    assert!(deck.view.preview.data.lines.is_empty());
    Ok(())
}

#[test]
fn search_uses_current_index_and_reader_goes_beyond_preview() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("记录");
    fs::create_dir(&root)?;
    fs::write(
        root.join("步骤.md"),
        format!(
            "{}{}\n末行 \n",
            "对照\n".repeat(1150),
            "背景".repeat(540) + "sb25"
        ),
    )?;
    let db = fixture(0);
    crate::register(&db, &root)?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    let mut deck = dashboard(&db);
    press(&mut deck, Key::Enter);
    press(&mut deck, Key::Down);
    press(&mut deck, Key::Enter);
    press(&mut deck, Key::End);
    assert!(render(&mut deck, 136, 31).contains("末行"));
    press(&mut deck, Key::Esc);
    press(&mut deck, Key::Enter);
    assert!(render(&mut deck, 136, 31).contains("末行"));
    press(&mut deck, Key::Esc);
    deck.find("sb25".into(), false)?;
    assert_eq!(deck.view.preview.data.hit, Some(1150));
    assert!(deck.view.preview.data.lines[3].contains("sb25"));
    db.execute("UPDATE locations SET state='missing'", [])?;
    deck.select_result()?;
    assert!(deck.view.preview.data.lines.is_empty());
    Ok(())
}

#[test]
fn workspace_figures_preserve_scope_and_return_to_same_project() -> Result<()> {
    let db = fixture(202);
    db.execute_batch("UPDATE records SET status='paused' WHERE id='proj0';
        INSERT INTO records(id,title,kind,status) VALUES('e','停下的测量','experiment','paused'),('a','旧课题','study','archived');")?;
    let mut deck = dashboard(&db);
    assert_eq!(deck.stats, [203, 1, 0, 0, 2]);
    press(&mut deck, Key::Down);
    let project = deck.id().to_owned();
    click_hit(&mut deck, Hit::Act(Action::Stat(4)));
    assert_eq!(deck.view.rows.len(), 2);
    assert!(deck.view.rows.iter().all(|r| r["status"] == "paused"));
    let frame = render(&mut deck, 136, 31);
    assert!(frame.contains("停下的测量") && !frame.contains("旧课题"));
    snapshot("paused-records", &frame);
    press(&mut deck, Key::Esc);
    assert_eq!(deck.id(), project);
    render(&mut deck, 136, 31);
    for k in [Key::Char('1'), Key::End, Key::Enter] {
        press(&mut deck, k);
    }
    assert_eq!(deck.view.stat, Some(4));
    press(&mut deck, Key::Esc);
    deck.direct(Action::Stat(0))?;
    press(&mut deck, Key::End);
    assert_eq!(deck.view.start, 200);
    assert!(render(&mut deck, 136, 31).contains("203/203"));
    for _ in 0..3 {
        press(&mut deck, Key::Up);
    }
    assert_eq!(deck.view.start, 0);
    assert_eq!(deck.view.pos, 199);
    Ok(())
}

#[test]
fn original_count_matches_inventory_and_all_copies() -> Result<()> {
    let (db, temp, _, _) = crate::materials::tests::file_batch()?;
    let before = ws::stat_rows(&db, 2, 0)?;
    assert_eq!(before.len(), 3);
    assert_eq!(before.len(), ws::stats(&db)?[2]);
    let root = temp.path().join("Documents");
    files::inventory::index(&db, &root, &AtomicBool::new(false))?;
    let after = ws::stat_rows(&db, 2, 0)?;
    assert_eq!(after.len(), 3);
    assert_eq!(after.len(), ws::stats(&db)?[2]);
    assert!(after.iter().all(|r| r["item_id"].is_number()));
    let mut deck = dashboard(&db);
    click_hit(&mut deck, Hit::Act(Action::Stat(2)));
    press(&mut deck, Key::Down);
    let path = deck.current()["path"].clone();
    press(&mut deck, Key::Enter);
    assert_eq!(deck.current()["path"], path);
    press(&mut deck, Key::Esc);
    assert_eq!(deck.current()["path"], path);
    Ok(())
}

#[test]
fn library_filter_keeps_only_indexed_descendants_and_restores_focus() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let root = files::normalized(scratch.path())?.join("归档");
    let dir = root.join("光路");
    for name in [
        "光路/复测/甲/步骤.MD",
        "光路/复测/乙/步骤.md",
        "光路/初测/光源.txt",
        "光路2/错误步骤.md",
    ] {
        let p = root.join(name);
        fs::create_dir_all(p.parent().unwrap())?;
        fs::write(p, name)?;
    }
    let db = fixture(0);
    files::add_root(&db, &root, None)?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    files::inventory::index(&db, &root, &AtomicBool::new(false))?;
    fs::write(dir.join("尚未清点的步骤.md"), "不在索引")?;
    let mut d = dashboard(&db);
    d.navigate(Page::Library)?;
    assert_eq!(d.current()["path"], json!(dir));
    press(&mut d, Key::Enter);
    press(&mut d, Key::Down);
    let path = d.current()["path"].clone();
    press(&mut d, Key::Char('/'));
    input(&mut d, "步骤.md");
    let frame = render(&mut d, 136, 31);
    snapshot("library-filter", &frame);
    assert_eq!(d.view.rows.len(), 5, "{frame}");
    assert_eq!(d.current()["depth"], 2);
    assert!(d
        .view
        .rows
        .iter()
        .all(|r| r["kind"] == "directory" || r["file_id"].is_string()));
    assert!(!frame.contains("光源") && !frame.contains("错误步骤"));
    press(&mut d, Key::End);
    press(&mut d, Key::Esc);
    assert_eq!(d.current()["path"], path);
    assert_eq!(d.view.shelf.folder, dir.to_str().unwrap());
    assert!(d.view.query.is_empty());
    assert!(ws::last(&db)?.is_none());
    Ok(())
}

#[test]
fn palace_mentions_are_quoted_and_confirmed_individually() -> Result<()> {
    let db = fixture(0);
    db.execute_batch(
        "INSERT INTO records(id,kind,title,summary) VALUES
        ('core','idea','重复脉冲','A17'),
        ('n1','experiment','复测','原始报告。复测中发现重复脉冲。下一段'),
        ('n2','note','参数','校对 a17 的步长。'),
        ('n3','study','另一台','A170 的结果'),
        ('n4','note','已有关系','重复脉冲'),
        ('n5','note','还有关系','A17');
        INSERT INTO aliases VALUES('core','A17');",
    )?;
    crate::memory::add_link(&db, "core", "n4", "来源", "记录")?;
    crate::memory::add_link(&db, "n5", "core", "线索", "记录")?;
    let mut deck = dashboard(&db);
    deck.recall_page(Page::Palace, Some("core"))?;
    press(&mut deck, Key::Char('w'));
    assert_eq!(deck.view.docs.len(), 2);
    assert_eq!(deck.view.docs[0]["basis"], "复测中发现重复脉冲。");
    assert_eq!(deck.view.docs[1]["mention"], "a17");
    let frame = render(&mut deck, 136, 31);
    assert!(frame.contains("提到这里") && frame.contains("复测中发现重复脉冲。"));
    snapshot("palace-mentions", &frame);
    press(&mut deck, Key::Enter);
    assert_eq!(deck.id(), "n1");
    press(&mut deck, Key::Esc);
    assert_eq!(deck.id(), "core");
    for confirm in [false, true] {
        press(&mut deck, Key::Char('l'));
        input(&mut deck, "验证");
        if confirm {
            confirm_choice(&mut deck, false)
        } else {
            press(&mut deck, Key::Esc)
        }
        assert_eq!(
            crate::memory::mentions(&db, "core")?.len(),
            if confirm { 1 } else { 2 }
        );
    }
    assert_eq!(
        crate::memory::adjacent(&db, "core", false, "验证")?[0]["basis"],
        "复测中发现重复脉冲。"
    );
    let frame = render(&mut deck, 136, 31);
    assert_eq!(frame.matches("复测中发现重复脉冲。").count(), 1);
    Ok(())
}

#[test]
fn move_and_undo_keep_favorite_and_stop_in_same_root() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = files::normalized(temp.path())?.join("光源");
    fs::create_dir(&root)?;
    let a = root.join("初测.txt");
    let b = root.join("复测.txt");
    fs::write(&a, "灯丝光谱\n".repeat(80))?;
    let db = fixture(0);
    let p = crate::register(&db, &root)?;
    files::scan(&db, &AtomicBool::new(false), |_| {})?;
    let id = field(&p, "id");
    let mut d = dashboard(&db);
    for k in [
        Key::Enter,
        Key::Down,
        Key::Char('w'),
        Key::Enter,
        Key::Down,
        Key::Down,
        Key::Esc,
    ] {
        press(&mut d, k);
    }
    let moved = files::execute(&db, &files::preview_move(&db, &a, &b)?)?;
    for file in [&b, &a] {
        if file == &a {
            files::execute(&db, &files::preview_undo(&db, field(&moved, "id"))?)?;
        }
        let docs = ws::docs(&db, id, "")?;
        assert_eq!(docs[0]["path"], json!(file));
        assert!(docs[0]["favorite"].is_number());
        let mut resumed = dashboard(&db);
        assert_eq!(resumed.current()["anchor"], json!(file));
        press(&mut resumed, Key::Enter);
        press(&mut resumed, Key::Enter);
        assert_eq!(resumed.view.body_scroll, 2);
    }
    Ok(())
}
