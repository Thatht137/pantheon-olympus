mod acropolis;
mod action;
mod assist;
mod desk;
mod edit;
mod editor;
mod harness;
mod icons;
mod paint;
mod start;
#[cfg(test)]
mod tests;
mod view;
#[cfg(windows)]
mod window;
mod work;

#[cfg(windows)]
pub(crate) use window::alert;

use crate::{brand, db, files};
use action::{Command, Overlay};
use anyhow::{ensure, Result};
use crossterm::{
    cursor::Show,
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode as Key, KeyEvent,
        KeyEventKind, KeyModifiers,
    },
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use editor::Editor;
use paint::{offset, skip};
pub(crate) use paint::{Look, Theme};
use ratatui::{backend::CrosstermBackend, Frame, Terminal};
use std::{
    io::{self, IsTerminal, Stdout},
    time::Duration,
};
use work::App;

enum Screen {
    Console(Terminal<CrosstermBackend<Stdout>>),
    #[cfg(windows)]
    Window(Box<Terminal<window::Window>>),
}

impl Screen {
    fn open(native: bool) -> Result<Self> {
        #[cfg(windows)]
        if native {
            return Ok(Self::Window(Box::new(Terminal::new(
                window::Window::open()?,
            )?)));
        }
        #[cfg(not(windows))]
        debug_assert!(!native);
        ensure!(
            interactive(),
            "请使用交互式终端或 CLI 查询 / Interactive terminal required"
        );
        terminal::enable_raw_mode()?;
        let mut output = io::stdout();
        let result = (|| {
            execute!(output, EnterAlternateScreen)?;
            match execute!(output, EnableBracketedPaste) {
                Err(e) if e.kind() != io::ErrorKind::Unsupported => return Err(e.into()),
                _ => {}
            }
            Ok(Self::Console(Terminal::new(CrosstermBackend::new(output))?))
        })();
        if result.is_err() {
            restore();
        }
        result
    }

    fn draw(&mut self, render: impl FnOnce(&mut Frame)) -> Result<()> {
        match self {
            Self::Console(t) => {
                t.draw(render)?;
            }
            #[cfg(windows)]
            Self::Window(t) => {
                if t.backend_mut().resize()? {
                    t.clear()?;
                }
                t.draw(render)?;
            }
        }
        Ok(())
    }

    fn next(&mut self, busy: bool, editing: bool) -> Result<Option<Event>> {
        let ev = match self {
            Self::Console(_) => {
                if busy && !event::poll(Duration::from_millis(140))? {
                    return Ok(None);
                }
                event::read()?
            }
            #[cfg(windows)]
            Self::Window(t) => {
                let Some(e) = t.backend_mut().read(busy, editing)? else {
                    return Ok(None);
                };
                e
            }
        };
        if matches!(ev, Event::Mouse(_)) && std::env::var_os("OLYMPUS_NO_MOUSE").is_some() {
            return Ok(None);
        }
        Ok(filter_key(ev, editing))
    }
}

fn restore() {
    let _ = execute!(
        io::stdout(),
        event::DisableMouseCapture,
        DisableBracketedPaste
    );
    let _ = execute!(io::stdout(), Show, LeaveAlternateScreen);
    let _ = terminal::disable_raw_mode();
}

impl Drop for Screen {
    fn drop(&mut self) {
        if matches!(self, Self::Console(_)) {
            restore();
        }
    }
}

fn interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

fn key(event: &Event) -> Option<Key> {
    if let Event::Key(k) = event {
        Some(k.code)
    } else {
        None
    }
}

fn ctrl(event: &Event, c: char) -> bool {
    matches!(event,Event::Key(KeyEvent { code:Key::Char(k), modifiers, ..}) if *k==c && modifiers.contains(KeyModifiers::CONTROL))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shortcuts {
    note: char,
    search: char,
}

impl Shortcuts {
    fn parse(note: &str, search: &str) -> Result<Self> {
        let read = |key: &str| -> Result<char> {
            let mut chars = key.chars();
            let c = chars.next().unwrap_or_default().to_ascii_lowercase();
            ensure!(
                chars.next().is_none() && "abdefgklnortuwxy".contains(c),
                "快捷键请使用单个字母 ABDEFGKLNORTUWXY"
            );
            Ok(c)
        };
        let map = Self {
            note: read(note)?,
            search: read(search)?,
        };
        ensure!(map.note != map.search, "速记和查找不能使用同一个快捷键");
        Ok(map)
    }

    fn load() -> Result<Self> {
        Self::parse(
            &std::env::var("OLYMPUS_NOTE_KEY").unwrap_or_else(|_| "n".into()),
            &std::env::var("OLYMPUS_SEARCH_KEY").unwrap_or_else(|_| "k".into()),
        )
    }

    fn map(self, key: char) -> Option<char> {
        match key.to_ascii_lowercase() {
            'c' | 'p' | 'z' => Some(key.to_ascii_lowercase()),
            c if c == self.note => Some('n'),
            c if c == self.search => Some('k'),
            _ => None,
        }
    }

    fn label(&self, line: &str) -> String {
        if line.starts_with("Ctrl+K") {
            line.replacen(
                "Ctrl+K",
                &format!("Ctrl+{}", self.search.to_ascii_uppercase()),
                1,
            )
        } else if line.starts_with("Ctrl+N") {
            line.replacen(
                "Ctrl+N",
                &format!("Ctrl+{}", self.note.to_ascii_uppercase()),
                1,
            )
        } else {
            line.into()
        }
    }
}

static COMMANDS: std::sync::OnceLock<Shortcuts> = std::sync::OnceLock::new();
fn shortcuts() -> Shortcuts {
    COMMANDS.get().copied().unwrap_or(Shortcuts {
        note: 'n',
        search: 'k',
    })
}

fn filter_key(mut event: Event, editing: bool) -> Option<Event> {
    if let Event::Key(k) = &mut event {
        if !editing {
            if k.modifiers
                .intersects(KeyModifiers::ALT | KeyModifiers::SUPER)
            {
                return None;
            }
            if k.modifiers.contains(KeyModifiers::CONTROL) {
                let Key::Char(c) = k.code else { return None };
                k.code = Key::Char(shortcuts().map(c)?);
                if k.kind == KeyEventKind::Repeat {
                    return None;
                }
            }
            if let Key::Char(c @ ('Q' | 'J' | 'K')) = k.code {
                k.code = Key::Char(c.to_ascii_lowercase());
            }
        }
        let repeatable = (editing && matches!(k.code, Key::Char(_)))
            || matches!(
                k.code,
                Key::Up
                    | Key::Down
                    | Key::Left
                    | Key::Right
                    | Key::Backspace
                    | Key::Delete
                    | Key::Char('j' | 'k')
            );
        if k.kind == KeyEventKind::Release || (k.kind == KeyEventKind::Repeat && !repeatable) {
            return None;
        }
    }
    Some(event)
}

pub fn about_fun(look: Look) -> Result<()> {
    if !interactive() {
        println!("{}\n{}", brand::FUN[0].0, brand::FUN[0].1);
        return Ok(());
    }
    let mut screen = Screen::open(false)?;
    let mut i = 0;
    loop {
        screen.draw(|f| {
            let area = f.area();
            look.fun(f, area, i)
        })?;
        let Some(ev) = screen.next(false, false)? else {
            continue;
        };
        if ctrl(&ev, 'c') {
            break;
        }
        match key(&ev) {
            Some(Key::Right | Key::Left) => i = 1 - i,
            Some(Key::Esc | Key::Enter | Key::Char('q')) => break,
            _ => {}
        }
    }
    Ok(())
}

fn choose_workspace(screen: &mut Screen, look: &mut Look) -> Result<Option<(String, bool)>> {
    let choices = [
        look.t("演示", "Demo"),
        look.t("新建空库", "Create workspace"),
        look.t("打开已有库", "Open workspace"),
    ];
    let mut cursor = 0;
    let mut input: Option<Editor> = None;
    let mut existing: Option<Vec<String>> = None;
    loop {
        let mut hits = vec![];
        screen.draw(|f| {
            let area = f.area();
            f.render_widget(ratatui::widgets::Block::default().style(look.base()), area);
            let title = if input.is_some() {
                look.t("新建空库", "New workspace")
            } else if existing.is_some() {
                look.t("打开已有库", "Open workspace")
            } else {
                "✦ OLYMPUS"
            };
            let inner = look.popup(f, area, title, 50, 13);
            let compact = inner.height < 9;
            if !compact && input.is_none() && existing.is_none() {
                look.text(f, inner, 0, "  P.A.N.T.H.E.O.N.", look.ice());
            }
            let body = skip(
                inner,
                if compact {
                    0
                } else if existing.is_some() || input.is_some() {
                    1
                } else {
                    2
                },
            );
            if let Some(editor) = &input {
                look.text(f, body, 0, look.t("工作区名称", "Name"), look.ice());
                editor.draw(f, body, 1, *look);
                if editor.value.trim().eq_ignore_ascii_case("demo") {
                    look.text(
                        f,
                        body,
                        3,
                        look.t("demo 是保留名", "demo is reserved"),
                        look.warn(),
                    );
                }
            } else if let Some(names) = &existing {
                if names.is_empty() {
                    look.text(
                        f,
                        body,
                        0,
                        look.t("暂无工作区", "No workspaces"),
                        look.soft(),
                    );
                }
                let visible = usize::from(body.height.saturating_sub(1));
                let start = offset(cursor, names.len(), visible);
                for (row, name) in names.iter().skip(start).take(visible).enumerate() {
                    hits.push((start::row(body, row as u16), row + start));
                    let active = row + start == cursor;
                    let label = format!(" {}  {name}", if active { "▸" } else { " " });
                    look.text(
                        f,
                        body,
                        row as u16,
                        &label,
                        if active {
                            look.selected()
                        } else {
                            look.panel()
                        },
                    );
                }
            } else {
                for (i, name) in choices.iter().enumerate() {
                    let row = i as u16 * if compact { 1 } else { 2 };
                    hits.push((start::row(body, row), i));
                    let active = cursor == i;
                    let line = format!(" {}  {}   {name}", if active { "▸" } else { " " }, i + 1);
                    look.text(
                        f,
                        body,
                        row,
                        &line,
                        if active {
                            look.selected()
                        } else {
                            look.panel()
                        },
                    );
                }
            }
            look.bar(
                f,
                inner,
                inner.height.saturating_sub(1),
                &[
                    ("Enter", look.t("选择", "Select")),
                    (
                        "Esc",
                        if input.is_some() || existing.is_some() {
                            look.t("返回", "Back")
                        } else {
                            look.t("退出", "Quit")
                        },
                    ),
                ],
            );
        })?;
        let Some(ev) = screen.next(false, input.is_some())? else {
            continue;
        };
        if ctrl(&ev, 'c') {
            return Ok(None);
        }
        if let Some(editor) = input.as_mut() {
            match key(&ev) {
                Some(Key::Enter) => {
                    let name = editor.value.trim();
                    if !name.is_empty() && !name.eq_ignore_ascii_case("demo") {
                        return Ok(Some((name.to_owned(), true)));
                    }
                }
                Some(Key::Esc) => input = None,
                _ => editor.edit(ev),
            }
            continue;
        }
        let count = existing.as_ref().map_or(choices.len(), Vec::len);
        let code = if let Some(i) = start::clicked(&ev, &hits) {
            cursor = i;
            Some(Key::Enter)
        } else {
            key(&ev)
        };
        if let Some(Key::Char(n @ '1'..='3')) = code {
            if existing.is_some() {
                continue;
            }
            cursor = (n as u8 - b'1') as usize;
        }
        match code {
            Some(Key::F(3)) => look.next_theme(),
            Some(Key::Esc) if existing.is_some() => {
                existing = None;
                cursor = 2;
            }
            Some(Key::Esc | Key::Char('q')) => return Ok(None),
            Some(Key::Down | Key::Tab | Key::Char('j')) => cursor = (cursor + 1) % count.max(1),
            Some(Key::Up | Key::BackTab | Key::Char('k')) => {
                cursor = if cursor > 0 {
                    cursor - 1
                } else {
                    count.saturating_sub(1)
                }
            }
            Some(Key::Enter | Key::Char('1'..='3')) => {
                if let Some(names) = &existing {
                    if let Some(name) = names.get(cursor) {
                        return Ok(Some((name.clone(), false)));
                    }
                } else {
                    match cursor {
                        0 => return Ok(Some(("demo".into(), true))),
                        1 => input = Some(Editor::default()),
                        _ => {
                            existing = Some(db::list()?);
                            cursor = 0;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn run(
    workspace: Option<String>,
    mut look: Look,
    native: bool,
    classic: bool,
    choose: bool,
) -> Result<()> {
    if !classic {
        let _ = COMMANDS.set(Shortcuts::load()?);
    }
    let mut screen = Screen::open(native)?;
    if !classic
        && matches!(screen, Screen::Console(_))
        && std::env::var_os("OLYMPUS_NO_MOUSE").is_none()
    {
        execute!(io::stdout(), event::EnableMouseCapture)?;
    }
    let mut target = workspace.or_else(|| {
        if classic || choose {
            None
        } else {
            start::last()
        }
    });
    loop {
        let selected = target.is_none();
        let (name, create) = if let Some(name) = target.take() {
            (name, false)
        } else if let Some(choice) = choose_workspace(&mut screen, &mut look)? {
            choice
        } else {
            return Ok(());
        };
        if name != "demo" {
            if create {
                ensure!(!db::exists(&name)?, "工作区已存在，请使用打开已有库");
            } else if let Some(plan) = db::upgrade::plan(&name)? {
                if !start::upgrade(&mut screen, &mut look, plan)? {
                    return Ok(());
                }
            }
        }
        let db = db::open(&name, create)?;
        if name != "demo" {
            files::recover(&db)?;
        }
        let mut app = App::prepare(&db, &name, look, classic)?;
        if classic {
            return classic_loop(&mut screen, &mut app);
        }
        if selected && name != "demo" {
            if let Err(e) = start::remember(&name) {
                app.fail(e);
            }
        }
        let Some(next) = acropolis::run(app, &mut screen)? else {
            return Ok(());
        };
        look = next;
    }
}

fn classic_loop(screen: &mut Screen, app: &mut App<'_>) -> Result<()> {
    loop {
        if let Err(err) = app.tick() {
            app.fail(err);
        }
        screen.draw(|f| app.draw(f))?;
        let editing = matches!(app.overlay, Overlay::Input { .. })
            || matches!(&app.overlay, Overlay::Menu(m) if m.filter.is_some());
        let busy = app.busy() || app.desk.as_ref().is_some_and(desk::Desk::polling);
        let ev = loop {
            let input = screen.next(busy || app.watch.is_some(), editing)?;
            if input.is_some() || busy || app.watch.as_ref().is_none_or(|w| w.pending()) {
                break input;
            }
        };
        let Some(ev) = ev else { continue };
        if ctrl(&ev, 'c') {
            break;
        }
        match app.handle(ev) {
            Ok(true) => break,
            Ok(false) => {}
            Err(err) => app.fail(err),
        }
    }
    Ok(())
}
