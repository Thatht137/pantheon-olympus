use super::*;
use super::{
    action::{Confirm, Input},
    paint::{fit, safe},
    work::{field, Focus, Lens, Section},
};
use crate::catalog;
use ratatui::backend::TestBackend;
use rusqlite::Connection;
use serde_json::{json, Value};
use unicode_width::UnicodeWidthStr;

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    crate::db::migrate(&db).unwrap();
    db
}

fn record(db: &Connection, kind: &str, title: &str) -> String {
    let data = catalog::edit(db, "create", &json!({"kind":kind,"title":title})).unwrap();
    field(&data, "id").to_owned()
}

fn keypress(app: &mut App, code: Key) {
    assert!(!app
        .handle(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))
        .unwrap());
}

fn screen(app: &mut App, width: u16, height: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(width, height)).unwrap();
    t.draw(|f| app.draw(f)).unwrap();
    let mut out = String::new();
    for row in t.backend().buffer().content().chunks(width.into()) {
        let mut skip = 0;
        for cell in row {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if !app.look.color {
                assert_eq!(cell.fg, ratatui::style::Color::Reset);
                assert_eq!(cell.bg, ratatui::style::Color::Reset);
            }
            out.push_str(cell.symbol());
            skip = cell.symbol().width().saturating_sub(1);
        }
        out.push('\n');
    }
    out
}

#[test]
fn editor_keeps_utf8_boundaries_and_shortcuts_are_literal() {
    let db = database();
    let mut app = App::new(&db, "sandbox", Look::new(false, false)).unwrap();
    keypress(&mut app, Key::Char('/'));
    for c in "q?jk/中文".chars() {
        keypress(&mut app, Key::Char(c));
    }
    keypress(&mut app, Key::Left);
    keypress(&mut app, Key::Backspace);
    app.handle(Event::Paste("合成".into())).unwrap();
    keypress(&mut app, Key::Enter);
    assert_eq!(app.query, "q?jk/合成文");
    keypress(&mut app, Key::Esc);
    assert!(app.query.is_empty());
    assert_eq!(fit("万神殿", 5), "万神…");
    assert!(!safe("a\u{1b}[31m").contains('\u{1b}'));
}

#[test]
fn cited_record_opens_from_settings_and_shows_extraction_gaps() {
    let db = database();
    let id = record(&db, "idea", "光谱观测");
    db.execute_batch(
        "INSERT INTO roots(id,path,state) VALUES('lab','demo','ready');
         INSERT INTO files(id,content_hash,size,media_type,extraction_state)
         VALUES('f','sample',4,'text/plain','failed');
         INSERT INTO locations(file_id,path,root_id) VALUES('f','demo/失读.txt','lab');",
    )
    .unwrap();
    let mut app = App::new(&db, "demo", Look::new(false, false)).unwrap();
    app.navigate(Section::Settings).unwrap();
    app.submit(Input::Question, "光谱".into()).unwrap();
    assert!(screen(&mut app, 100, 24).contains("demo/失读.txt"));
    keypress(&mut app, Key::Char('l'));
    keypress(&mut app, Key::Enter);
    assert_eq!(app.id(), id);
    let shown = screen(&mut app, 100, 24);
    assert!(shown.contains("2  关系图") && shown.contains("光谱观测"));
}

#[test]
fn selected_uuid_and_query_survive_changes_in_view() {
    let db = database();
    let project = record(&db, "project", "测量平台");
    let award = record(&db, "award", "合成星桥奖");
    catalog::edit(
        &db,
        "link",
        &json!({"from_id":project,"relation":"获得","to_id":award}),
    )
    .unwrap();
    catalog::edit(
        &db,
        "event",
        &json!({"record_id":award,"kind":"获奖","date_value":"2025"}),
    )
    .unwrap();
    let mut app = App::new(&db, "sandbox", Look::new(false, false)).unwrap();
    let q = "星桥 type:award year:2025";
    app.search(q.into()).unwrap();
    for expected in [Lens::Museum, Lens::Timeline, Lens::Graph, Lens::Tree] {
        keypress(&mut app, Key::F(2));
        assert!(app.lens == expected);
        assert_eq!(app.query, q);
        assert_eq!(app.id(), award);
    }
    app.search(String::new()).unwrap();
    app.go(&award).unwrap();
    assert_eq!(app.rows.len(), 2);
    keypress(&mut app, Key::Down);
    keypress(&mut app, Key::Enter);
    assert_eq!(app.id(), project);
    keypress(&mut app, Key::Esc);
    assert_eq!(app.id(), award);
}

#[test]
fn responsive_breakpoints_and_no_color() {
    let db = database();
    record(&db, "idea", "示波器与传感器");
    let mut app = App::new(&db, "sandbox", Look::new(true, true)).unwrap();
    for width in [40, 79, 80, 119, 120, 150] {
        let text = screen(&mut app, width, 23);
        assert!(text.contains("sandbox"));
        assert!(text.contains("LOCAL"));
        assert!(text.contains("示波器与传感器"));
        assert_eq!(text.contains("Navigate"), width >= 80);
        assert_eq!(text.contains("3  Record"), width >= 120);
        keypress(&mut app, Key::Enter);
        let detail = screen(&mut app, width, 23);
        assert!(detail.contains("3  Record"));
        if (80..120).contains(&width) {
            assert!(detail.contains("2  Files") && !detail.contains("Navigate"));
            assert_eq!(detail.matches("示波器与传感器").count(), 2);
        }
        keypress(&mut app, Key::Esc);
    }
    for (width, height) in [(1, 1), (12, 3), (36, 7), (79, 10)] {
        screen(&mut app, width, height);
    }
    app.navigate(Section::Settings).unwrap();
    keypress(&mut app, Key::Enter);
    assert!(screen(&mut app, 80, 24).contains("设置"));
    keypress(&mut app, Key::Down);
    keypress(&mut app, Key::Enter);
    assert!(app.look.color);
}

#[test]
fn metadata_and_default_cancel_do_not_touch_originals() {
    let db = database();
    let mut app = App::new(&db, "sandbox", Look::new(false, false)).unwrap();
    app.submit(Input::New("idea".into()), "合成实验".into())
        .unwrap();
    let id = app.id().to_owned();
    assert!(!id.is_empty());
    app.submit(Input::Alias, "示波器".into()).unwrap();
    app.submit(Input::Tag, "研究".into()).unwrap();
    app.submit(Input::Date("首次实验".into()), "".into())
        .unwrap();
    app.command(Command::SetStatus("paused".into())).unwrap();
    app.command(Command::Status).unwrap();
    keypress(&mut app, Key::Esc);
    app.search("示波器 tag:研究 status:paused".into()).unwrap();
    assert_eq!(app.id(), id);
    app.sheet(
        "预览",
        vec!["原路径".into(), "目标路径".into()],
        Some(Confirm::Move(Value::Null)),
        None,
    );
    for width in [45, 80, 120] {
        assert!(screen(&mut app, width, 16).contains("取消"));
    }
    keypress(&mut app, Key::Enter);
    assert!(matches!(app.overlay, Overlay::None));
    assert!(app.message.contains("已取消"));
    let count: usize = db
        .query_row("SELECT count(*) FROM operations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn demo_is_read_only_and_about_menu_starts_with_second_explanation() {
    let db = database();
    record(&db, "note", "虚构档案");
    let mut app = App::new(&db, "demo", Look::new(false, false)).unwrap();
    for c in ['r', 's', 'e', 'u', 'n', 'm'] {
        keypress(&mut app, Key::Char(c));
        assert!(!app.busy());
        assert!(matches!(app.overlay, Overlay::None));
        assert!(app.message.contains("只读"));
    }
    app.handle(Event::Key(KeyEvent::new(
        Key::Char('p'),
        KeyModifiers::CONTROL,
    )))
    .unwrap();
    let menu = screen(&mut app, 120, 28);
    assert!(menu.contains("命令面板"));
    assert!(!menu.contains("Ctrl+P"));
    assert!(!menu.contains("登记项目"));
    keypress(&mut app, Key::Esc);
    keypress(&mut app, Key::Char('?'));
    keypress(&mut app, Key::Down);
    keypress(&mut app, Key::Enter);
    keypress(&mut app, Key::Enter);
    assert!(screen(&mut app, 120, 28).contains("Preserve."));
    keypress(&mut app, Key::Esc);
    keypress(&mut app, Key::Down);
    keypress(&mut app, Key::Enter);
    assert!(screen(&mut app, 120, 28).contains("Programmer Avoids"));
    keypress(&mut app, Key::Right);
    assert!(screen(&mut app, 120, 28).contains("Probably Another"));
    assert!(app.focus == Focus::Results);
}

#[test]
fn icons_fit_two_cells_and_keep_labels_aligned() {
    let db = database();
    record(&db, "note", "档案编号 001");
    let mut app = App::new(&db, "demo", Look::new(true, false)).unwrap();
    for icon in icons::ALL {
        assert_eq!(icon.width(), 2, "{icon}");
    }
    for english in [false, true] {
        app.look.en = english;
        for width in [80, 120, 132] {
            let body = screen(&mut app, width, 26);
            assert!(body.contains("✦ OLYMPUS"));
            for s in work::SECTIONS {
                assert_eq!(s.icon().width(), 2);
                assert!(body.contains(&format!("{} {}", s.icon(), s.label(app.look))));
            }
            assert!(body.lines().all(|line| line.width() == width as usize));
        }
    }
}

#[test]
fn only_header_shows_filtered_position() {
    let db = database();
    let mut app = App::new(&db, "demo", Look::new(false, false)).unwrap();
    let header = |app: &mut App, page: &str| {
        for width in [61, 90, 132] {
            let body = screen(app, width, 25);
            let first = body.lines().next().unwrap().trim_end();
            assert!(first.ends_with(page), "{first}");
            assert!(!first.contains("索引") && !first.contains("Index"));
            assert_eq!(body.matches(page).count(), 1);
        }
    };
    header(&mut app, "0/0");
    record(&db, "project", "光测平台");
    record(&db, "idea", "补偿电路");
    app.refresh("").unwrap();
    header(&mut app, "1/2");
    keypress(&mut app, Key::Down);
    header(&mut app, "2/2");
    app.look.en = true;
    app.search("光测".into()).unwrap();
    header(&mut app, "1/1");
    app.search("无此记录".into()).unwrap();
    header(&mut app, "0/0");
}

#[test]
fn shortcut_keys_do_not_fire_in_text_fields() {
    let ev = |c| Event::Key(KeyEvent::new(Key::Char(c), KeyModifiers::NONE));
    for (from, to) in [('Q', 'q'), ('J', 'j'), ('K', 'k'), ('I', 'I'), ('O', 'O')] {
        assert_eq!(filter_key(ev(from), false), Some(ev(to)));
        assert_eq!(filter_key(ev(from), true), Some(ev(from)));
    }
    let mut letter = KeyEvent::new(Key::Char('q'), KeyModifiers::NONE);
    letter.kind = KeyEventKind::Repeat;
    assert!(filter_key(Event::Key(letter), false).is_none());
    assert!(filter_key(Event::Key(letter), true).is_some());
    assert!(filter_key(
        Event::Key(KeyEvent::new(Key::Char('q'), KeyModifiers::CONTROL)),
        false
    )
    .is_none());
}

#[test]
fn themes_change_colors_without_changing_the_record() {
    use clap::ValueEnum;
    let db = database();
    let id = record(&db, "note", "山岚光谱 07");
    let mut app = App::new(&db, "demo", Look::new(false, false)).unwrap();
    app.search("山岚".into()).unwrap();
    let original = screen(&mut app, 132, 26);
    let mut backgrounds = std::collections::HashSet::new();
    for &theme in Theme::value_variants() {
        assert_eq!(app.look.theme, theme);
        assert!(backgrounds.insert(app.look.panel().bg));
        assert_eq!(screen(&mut app, 132, 26), original);
        assert_eq!(app.id(), id);
        assert_eq!(app.query, "山岚");
        keypress(&mut app, Key::F(3));
    }
    assert_eq!(app.look.theme, Theme::Obsidian);
    app.command(Command::Themes).unwrap();
    assert!(screen(&mut app, 90, 20).contains("羊皮纸"));
    keypress(&mut app, Key::Down);
    keypress(&mut app, Key::Enter);
    assert_eq!(app.look.theme, Theme::Vellum);
    keypress(&mut app, Key::Char('/'));
    keypress(&mut app, Key::F(3));
    assert_eq!(app.look.theme, Theme::Vellum);
    keypress(&mut app, Key::Esc);
    app.command(Command::Color).unwrap();
    keypress(&mut app, Key::F(3));
    assert_eq!(app.look.theme, Theme::Vellum);
    assert!(!app.look.color);
    screen(&mut app, 61, 18);
}

#[test]
fn local_highlights_keep_children_out_of_the_main_lists() {
    let db = database();
    let parent = record(&db, "project", "Harbor");
    let child = record(&db, "project", "Lantern");
    let note = record(&db, "note", "航海笔记");
    let study = record(&db, "study", "星轨观测");
    let artifact = record(&db, "exhibit", "航海图");
    let map = record(&db, "map", "潮汐构想");
    db.execute(
        "INSERT INTO highlights VALUES(0,?1,'总集','港湾','🧭'),(1,?2,'00','灯塔','🔭')",
        [&parent, &child],
    )
    .unwrap();
    db.execute("INSERT INTO tags VALUES(?1,'观测'),(?1,'星图')", [&study])
        .unwrap();
    let mut app = App::new(&db, "scratch", Look::new(true, false)).unwrap();
    assert_eq!(app.rows.len(), 5);
    assert_eq!(app.id(), parent);
    for width in [61, 90, 132] {
        keypress(&mut app, Key::Char('1'));
        let body = screen(&mut app, width, 27);
        assert!(body.contains("港湾") && body.contains("设置"));
        keypress(&mut app, Key::Char('2'));
    }
    keypress(&mut app, Key::Enter);
    assert!(app.section == Section::Highlights);
    assert_eq!(app.rows.len(), 2);
    keypress(&mut app, Key::Down);
    assert_eq!(app.id(), child);
    let body = screen(&mut app, 132, 27);
    assert!(body.contains("Lantern") && body.contains("灯塔") && body.contains("🔭 00"));
    for _ in 0..4 {
        keypress(&mut app, Key::F(2));
        assert_eq!(app.id(), child);
    }
    for (section, id) in [
        (Section::Projects, parent),
        (Section::Research, study),
        (Section::Library, note),
        (Section::Museum, artifact),
        (Section::Palace, map),
    ] {
        app.navigate(section).unwrap();
        assert_eq!(app.rows.len(), 1);
        assert_eq!(app.id(), id);
    }
    let demo = App::new(&db, "demo", Look::new(true, false)).unwrap();
    assert!(!demo.sections.contains(&Section::Highlights));
    let other = database();
    let empty = App::new(&other, "local", Look::new(true, false)).unwrap();
    assert_eq!(empty.sections.len(), 10);
    assert!(empty.featured.is_none());
}

#[test]
fn archive_keeps_type_icons_and_titles_separate() {
    let db = database();
    let kinds = [
        ("file", "文件"),
        ("project", "项目"),
        ("award", "奖项"),
        ("paper", "论文"),
        ("experience", "经历"),
        ("note", "笔记"),
        ("achievement", "成果"),
        ("experiment", "实验"),
        ("idea", "灵感"),
        ("discovery", "发现"),
    ];
    let mut seen = std::collections::HashSet::new();
    for (kind, _) in kinds {
        let icon = view::kind_icon(kind);
        assert_eq!(icon.width(), 2);
        assert!(seen.insert(icon));
        db.execute(
            "INSERT INTO records(id,kind,title,status) VALUES(?1,?1,?2,'archived')",
            rusqlite::params![kind, format!("编号 {kind}")],
        )
        .unwrap();
    }
    record(&db, "idea", "未归档");
    let mut app = App::new(&db, "scratch", Look::new(true, false)).unwrap();
    app.navigate(Section::Archived).unwrap();
    for english in [false, true] {
        app.look.en = english;
        for width in [61, 90, 132] {
            let body = screen(&mut app, width, 32);
            assert!(!body.contains("未归档"));
            for (kind, zh) in kinds {
                let label = app.look.t(zh, kind);
                let gap = " ".repeat((if english { 12 } else { 7 }) - label.width());
                let entry = format!("{} {label}{gap}编号 {kind}", view::kind_icon(kind));
                assert!(body.contains(&entry), "{width}: {entry}\n{body}");
            }
        }
    }
    app.look.en = false;
    app.command(Command::New).unwrap();
    assert!(screen(&mut app, 90, 28).contains("🏆 奖项"));
}

#[test]
fn tools_keep_selection_and_demo_boundaries() {
    let db = database();
    let tmp = tempfile::tempdir().unwrap();
    db.execute("INSERT INTO settings VALUES('mode','demo')", [])
        .unwrap();
    crate::demo::seed(&db, tmp.path()).unwrap();
    db.pragma_update(None, "query_only", true).unwrap();
    let mut app = App::new(&db, "demo", Look::new(true, false)).unwrap();
    let id = app.id().to_owned();
    keypress(&mut app, Key::F(4));
    for (i, page) in desk::PAGES.into_iter().enumerate() {
        if i > 0 {
            keypress(&mut app, Key::Right);
        }
        assert_eq!(app.desk.as_ref().unwrap().page, page);
        assert!(!app.desk.as_ref().unwrap().polling());
        for w in [1, 24, 61, 79, 80, 119, 120, 132] {
            let body = screen(&mut app, w, 25);
            if w >= 61 {
                assert!(body.contains(page.title(app.look)));
                assert!(!body.contains("0/0"));
                assert!(!body.contains(" · "));
            }
        }
        keypress(&mut app, Key::Enter);
        assert!(matches!(app.overlay, Overlay::Sheet(_)));
        keypress(&mut app, Key::Esc);
    }
    keypress(&mut app, Key::F(4));
    assert_eq!(app.id(), id);
    assert!(app.desk.is_none());
    assert!(!app.busy());
    app.navigate(Section::Tools).unwrap();
    keypress(&mut app, Key::Char('5'));
    keypress(&mut app, Key::Char(']'));
    assert_eq!(app.desk.as_ref().unwrap().year, Some(2026));
    keypress(&mut app, Key::Char('['));
    assert!(app.desk.as_ref().unwrap().year.is_none());
    keypress(&mut app, Key::Char('4'));
    keypress(&mut app, Key::Char('/'));
    for c in "示波器".chars() {
        keypress(&mut app, Key::Char(c));
    }
    keypress(&mut app, Key::Enter);
    assert_eq!(app.desk.as_ref().unwrap().len(), 1);
    keypress(&mut app, Key::Char('o'));
    assert_eq!(app.record["kind"], "experiment");
    assert!(app.desk.is_none());
    keypress(&mut app, Key::Esc);
    assert_eq!(app.desk.as_ref().unwrap().query, "示波器");
    keypress(&mut app, Key::Esc);
    assert_eq!(app.desk.as_ref().unwrap().query, "");
    keypress(&mut app, Key::Esc);
    assert!(app.desk.is_none());
}

#[test]
fn both_local_model_prompts_default_to_cancel() {
    let db = database();
    db.execute("INSERT INTO settings VALUES('mode','local')", [])
        .unwrap();
    let id = record(&db, "experiment", "蓝桥探测器");
    db.execute("INSERT INTO evidence(id,record_id,field,value,review_state) VALUES('e',?,'波长','430 nm','verified')",[&id]).unwrap();
    let mut app = App::new(&db, "lab", Look::new(false, false)).unwrap();
    keypress(&mut app, Key::Char('I'));
    keypress(&mut app, Key::Enter);
    assert_eq!(app.record["privacy"], "local");
    keypress(&mut app, Key::Char('I'));
    keypress(&mut app, Key::Right);
    keypress(&mut app, Key::Enter);
    assert_eq!(app.record["privacy"], "request");
    for c in "synthetic 12345".chars() {
        keypress(&mut app, Key::Char(c));
    }
    keypress(&mut app, Key::Enter);
    for c in "实验波长是多少".chars() {
        keypress(&mut app, Key::Char(c));
    }
    keypress(&mut app, Key::Enter);
    let view = screen(&mut app, 110, 27);
    assert!(
        view.contains("127.0.0.1:12345")
            && view.contains("430 nm")
            && view.contains("实验波长是多少")
    );
    keypress(&mut app, Key::Enter);
    assert!(!app.busy());
    app.command(Command::Access).unwrap();
    assert_eq!(app.record["privacy"], "local");
}

#[test]
fn panes_and_quiet_idle_screen() {
    let db = database();
    record(&db, "idea", "雨后观测");
    let mut app = App::new(&db, "sandbox", Look::new(false, false)).unwrap();
    for width in [38, 60, 80, 95, 120, 144] {
        let body = screen(&mut app, width, 27);
        assert!(!body.contains('·'));
        assert!(!body.contains("type:award"));
        assert!(!body.contains("未关联路径"));
        assert!(!body.contains("字段证据"));
        assert!(body.contains("雨后观测"));
    }
    for (ch, focus) in [
        ('1', Focus::Nav),
        ('2', Focus::Results),
        ('3', Focus::Detail),
    ] {
        keypress(&mut app, Key::Char(ch));
        assert!(app.focus == focus);
    }
    keypress(&mut app, Key::Char('/'));
    keypress(&mut app, Key::Char('1'));
    let search = screen(&mut app, 100, 20);
    assert!(search.contains("> 1") && search.contains("搜索"));
    assert!(!search.contains("type:award") && !search.contains("Ctrl+P"));
    assert_eq!(search.matches("Enter").count(), 1);
    keypress(&mut app, Key::Enter);
    assert_eq!(app.query, "1");
    for key in [Key::Enter, Key::Char('3'), Key::Right] {
        keypress(&mut app, key);
        assert!(app.focus == Focus::Results);
    }
    let empty = screen(&mut app, 132, 24);
    assert!(empty.contains("没有匹配项"));
    assert!(!empty.contains("3  档案") && !empty.contains("详情"));
}

#[test]
fn evidence_keeps_sources_and_exceptions() {
    let db = database();
    record(&db, "award", "测试 · 奖项");
    let mut app = App::new(&db, "sandbox", Look::new(false, false)).unwrap();
    app.record["evidence"] = json!([
        {"field":"year", "value":"2025", "origin":"manual", "review_state":"verified", "locator":"证书下方"},
        {"field":"level", "value":"国家级", "origin":"manual", "review_state":"verified", "locator":"编号 01234567890123456789012345 NATIONAL GOLD"}
    ]);
    let body = screen(&mut app, 120, 26);
    assert_eq!(body.matches("已核实").count(), 1);
    assert!(body.contains("测试 · 奖项"));
    assert!(body.contains("证书下方"));
    assert!(body.contains("GOLD"));
    app.record["evidence"][1]["review_state"] = json!("pending");
    app.record["evidence"][1]["conflict"] = json!(1);
    let body = screen(&mut app, 120, 26);
    assert!(body.contains("冲突") && body.contains("待核实") && body.contains("已核实"));
}

#[test]
fn recent_view_and_suggested_group_review() {
    let db = database();
    db.execute_batch(
        "INSERT INTO inventory_sources(id,path,files) VALUES(1,'/lab',2);
        INSERT INTO inventory_directories VALUES(1,1,'/lab');
        INSERT INTO inventory_items VALUES(1,1,'001.md',8,1),(2,1,'002.md',9,2);
        INSERT INTO inventory_recent(item_id,change) VALUES(1,'modified'),(2,'added');
        INSERT INTO suggestions VALUES('draft:lab','study','合成测试');
        INSERT INTO suggestion_items VALUES('draft:lab',1,'星云密度','第一段');",
    )
    .unwrap();
    let mut app = App::new(&db, "sandbox", Look::new(false, false)).unwrap();
    assert!(app.sections.contains(&Section::Recent));
    keypress(&mut app, Key::F(6));
    let page = screen(&mut app, 125, 30);
    assert!(page.contains("最近更新") && page.contains("002.md"));
    keypress(&mut app, Key::Enter);
    assert!(matches!(&app.overlay,Overlay::Sheet(s) if s.locate));
    keypress(&mut app, Key::Esc);
    keypress(&mut app, Key::Char('a'));
    keypress(&mut app, Key::Esc);
    app.navigate(Section::Research).unwrap();
    assert_eq!(app.id(), "draft:lab");
    assert!(screen(&mut app, 125, 30).contains("待核实"));
    keypress(&mut app, Key::Char('f'));
    assert!(screen(&mut app, 125, 30).contains("星云密度"));
    keypress(&mut app, Key::Esc);
    keypress(&mut app, Key::Char('g'));
    keypress(&mut app, Key::Enter);
    assert!(matches!(&app.overlay,Overlay::Sheet(s) if !s.yes));
    keypress(&mut app, Key::Enter);
    assert_eq!(app.id(), "draft:lab");
    app.command(Command::ReviewDraft(false)).unwrap();
    keypress(&mut app, Key::Right);
    keypress(&mut app, Key::Enter);
    assert!(app.rows.is_empty());
    assert_eq!(crate::files::inventory::count(&db).unwrap(), 2);
}

#[test]
fn capture_and_lookup_bindings_leave_reserved_keys_alone() {
    let map = Shortcuts::parse("R", "b").unwrap();
    assert_eq!(map.map('r'), Some('n'));
    assert_eq!(map.map('b'), Some('k'));
    assert_eq!(map.map('k'), None);
    assert_eq!(map.map('c'), Some('c'));
    assert_eq!(map.label("Ctrl+K   全库查找"), "Ctrl+B   全库查找");
    for v in ["", "c", "z", "m", "P", "v", "b", "Ctrl+n"] {
        assert!(Shortcuts::parse(v, "B").is_err());
    }
}
