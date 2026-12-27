use super::*;
use crate::db::upgrade::{self, Plan};
use anyhow::Context;
use crossterm::event::{MouseButton, MouseEventKind};
use ratatui::{layout::Rect, widgets::Block};
use rusqlite::Connection;
use std::{fs, io::Write, thread};

const LAST: &str = ".olympus-last";

pub(super) fn last() -> Option<String> {
    let file = db::home().ok()?.join(LAST);
    db::safe_path(&file).ok()?;
    if fs::metadata(&file).ok()?.len() > 96 {
        return None;
    }
    let name = fs::read_to_string(file).ok()?;
    (name != "demo" && db::exists(&name).ok()?).then_some(name)
}

pub(super) fn remember(name: &str) -> Result<()> {
    let home = db::home()?;
    let file = home.join(LAST);
    db::safe_path(&file)?;
    let mut tmp = tempfile::NamedTempFile::new_in(&home)?;
    tmp.write_all(name.as_bytes())?;
    tmp.persist(file)?;
    Ok(())
}

pub(super) fn clicked(event: &Event, rows: &[(Rect, usize)]) -> Option<usize> {
    let Event::Mouse(m) = event else { return None };
    if m.kind != MouseEventKind::Down(MouseButton::Left) {
        return None;
    }
    rows.iter().find_map(|(r, n)| {
        (m.column >= r.x && m.column < r.right() && m.row >= r.y && m.row < r.bottom())
            .then_some(*n)
    })
}

pub(super) fn row(bounds: Rect, i: u16) -> Rect {
    let r = skip(bounds, i);
    paint::head(r, 1)
}

pub(super) fn upgrade(screen: &mut Screen, l: &mut Look, plan: Plan) -> Result<bool> {
    let mut pos = 0;
    let mut error = String::new();
    let mut scroll = 0usize;
    let mut job: Option<thread::JoinHandle<Result<()>>> = None;
    let mut redraw = true;
    let mut hits = vec![];
    let mut max = 0;
    loop {
        if job.as_ref().is_some_and(|j| j.is_finished()) {
            match job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("升级中断")))
            {
                Ok(()) => return Ok(true),
                Err(e) => {
                    error = if e.downcast_ref::<rusqlite::Error>().is_some()
                        && e.chain().count() == 1
                    {
                        l.t(
                            "请关闭其他连接并核对工作区",
                            "Close other connections and check this workspace",
                        )
                        .into()
                    } else {
                        e.to_string().lines().next().unwrap_or("").to_string()
                    };
                    pos = 1;
                    scroll = 0;
                    redraw = true;
                }
            }
        }
        if redraw {
            hits.clear();
            screen.draw(|f| {
                let area = f.area();
                f.render_widget(Block::default().style(l.base()), area);
                let title = format!(
                    "{}   v{} → v{}",
                    l.t("工作区升级", "Workspace upgrade"),
                    plan.from,
                    plan.to
                );
                let r = l.popup(f, area, &title, 98, 16);
                let foot = r.height.saturating_sub(5);
                let mut lines = vec![];
                if !error.is_empty() {
                    lines.extend(view::wrap(&error, r.width));
                }
                let warning = lines.len();
                lines.extend(view::wrap(
                    &format!(
                        "{}   {}\n{}   {}\n{}   {} MiB     {}   {} MiB",
                        l.t("原库", "Source"),
                        plan.path.display(),
                        l.t("备份", "Backup"),
                        plan.backup.display(),
                        l.t("预计所需", "Required"),
                        plan.needed.div_ceil(1 << 20),
                        l.t("可用", "Free"),
                        plan.free >> 20
                    ),
                    r.width,
                ));
                max = lines.len().saturating_sub(foot as usize);
                scroll = scroll.min(max);
                for (n, s) in lines.iter().skip(scroll).take(foot as usize).enumerate() {
                    l.text(
                        f,
                        r,
                        n as u16,
                        s,
                        if n + scroll < warning {
                            l.warn()
                        } else {
                            l.panel()
                        },
                    );
                }
                if job.is_some() {
                    l.text(
                        f,
                        r,
                        foot,
                        l.t("正在备份并校验档案", "Backing up and verifying records"),
                        l.ice(),
                    );
                    return;
                }
                let names = [
                    l.t("退出", "Quit"),
                    l.t("只读打开", "Open read-only"),
                    l.t("备份后升级", "Back up and upgrade"),
                ];
                for (i, label) in names.iter().enumerate() {
                    let y = foot + i as u16;
                    let style = if pos == i {
                        l.selected()
                    } else if i == 2 && plan.needed > plan.free {
                        l.warn()
                    } else {
                        l.panel()
                    };
                    l.text(
                        f,
                        r,
                        y,
                        &format!(" {}  {label}", if i == pos { "▸" } else { " " }),
                        style,
                    );
                    hits.push((row(r, y), i));
                }
                let more = if max > 0 {
                    ("PgUp/PgDn", l.t("路径", "Paths"))
                } else {
                    ("Esc", l.t("退出", "Quit"))
                };
                l.bar(
                    f,
                    r,
                    r.height.saturating_sub(1),
                    &[("Enter", l.t("选择", "Select")), more],
                );
            })?;
            redraw = false;
        }
        let Some(ev) = screen.next(job.is_some(), false)? else {
            continue;
        };
        redraw = true;
        if job.is_some() {
            redraw = matches!(ev, Event::Resize(..));
            continue;
        }
        if ctrl(&ev, 'c') {
            return Ok(false);
        }
        let mut k = key(&ev);
        if let Some(i) = clicked(&ev, &hits) {
            if pos != i && i == 2 {
                pos = i;
                continue;
            }
            pos = i;
            k = Some(Key::Enter);
        }
        match k {
            Some(Key::Up | Key::BackTab | Key::Char('k')) => pos = (pos + 2) % 3,
            Some(Key::Down | Key::Tab | Key::Char('j')) => pos = (pos + 1) % 3,
            Some(Key::F(3)) => l.next_theme(),
            Some(Key::PageDown) => scroll = (scroll + 1).min(max),
            Some(Key::PageUp) => scroll = scroll.saturating_sub(1),
            Some(Key::Esc | Key::Char('q')) => return Ok(false),
            Some(Key::Enter) if pos == 0 => return Ok(false),
            Some(Key::Enter) if pos == 1 => {
                browse(screen, l, &plan)?;
                return Ok(false);
            }
            Some(Key::Enter) => {
                if plan.free < plan.needed {
                    error = l.t("空间不足", "Insufficient space").into();
                    continue;
                }
                let request = plan.clone();
                job = Some(thread::spawn(move || upgrade::apply(&request)));
            }
            _ => {}
        }
    }
}

fn titles(db: &Connection, filter: &str, offset: usize) -> Result<Vec<(String, String)>> {
    let mut query=db.prepare("SELECT id,kind||'    '||title FROM records r WHERE ?1='' OR instr(lower(title),lower(?1))>0
        OR instr(lower(id),lower(?1))>0 OR EXISTS(SELECT 1 FROM aliases a WHERE a.record_id=r.id AND instr(lower(a.alias),lower(?1))>0)
        ORDER BY updated_at DESC,id LIMIT 101 OFFSET ?2")?;
    let rows = query.query_map(rusqlite::params![filter, offset], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn details(db: &Connection, id: &str) -> Result<String> {
    let mut body: String = db.query_row(
        "SELECT title||char(10)||summary FROM records WHERE id=?",
        [id],
        |r| r.get(0),
    )?;
    let mut q=db.prepare("SELECT alias FROM aliases WHERE record_id=?1 UNION ALL
        SELECT '#'||tag FROM tags WHERE record_id=?1 UNION ALL
        SELECT field||'   '||value||'    '||coalesce(locator,'')||'    '||review_state FROM evidence WHERE record_id=?1")?;
    for item in q.query_map([id], |r| r.get::<_, String>(0))? {
        body.push('\n');
        body.push_str(&item?);
    }
    Ok(body)
}

fn browse(screen: &mut Screen, l: &mut Look, plan: &Plan) -> Result<()> {
    let db = upgrade::read(&plan.path)?;
    let mut filter = String::new();
    let mut rows = titles(&db, "", 0)?;
    let (mut page, mut pos, mut scroll) = (0usize, 0usize, 0usize);
    let mut input: Option<Editor> = None;
    let mut body: Option<String> = None;
    loop {
        let mut hits = vec![];
        let mut max = 0;
        screen.draw(|f| {
            let area = f.area();
            f.render_widget(Block::default().style(l.base()), area);
            let title = format!(
                "OLYMPUS   {}   v{}   {}",
                l.t("只读", "Read only"),
                plan.from,
                filter
            );
            let r = l.box_in(f, area, &title, true);
            let h = r.height.saturating_sub(2);
            if let Some(text) = &body {
                let lines = view::wrap(text, r.width);
                max = lines.len().saturating_sub(h as usize);
                scroll = scroll.min(max);
                for (i, line) in lines.iter().skip(scroll).take(h as usize).enumerate() {
                    l.text(
                        f,
                        r,
                        i as u16,
                        line,
                        if i + scroll == 0 { l.gold() } else { l.panel() },
                    );
                }
            } else {
                let count = rows.len().min(100);
                if count == 0 {
                    l.text(f, r, 0, l.t("没有匹配的档案", "No records"), l.soft())
                }
                let start = offset(pos, count, h as usize);
                for (n, (_, title)) in rows
                    .iter()
                    .take(count)
                    .skip(start)
                    .take(h as usize)
                    .enumerate()
                {
                    let line = format!("{:>4}    {title}", page + start + n + 1);
                    l.text(
                        f,
                        r,
                        n as u16,
                        &line,
                        if start + n == pos {
                            l.selected()
                        } else {
                            l.panel()
                        },
                    );
                    hits.push((row(r, n as u16), start + n));
                }
            }
            let pairs = if let Some(editor) = &input {
                editor.draw(f, r, h, *l);
                [
                    ("Enter", l.t("查找", "Find")),
                    ("Esc", l.t("取消", "Cancel")),
                ]
            } else if body.is_some() {
                [("↑↓", l.t("滚动", "Scroll")), ("Esc", l.t("返回", "Back"))]
            } else {
                [("/", l.t("查找", "Find")), ("Enter", l.t("详情", "View"))]
            };
            l.bar(f, r, h + 1, &pairs);
        })?;
        let Some(ev) = screen.next(false, input.is_some())? else {
            continue;
        };
        if ctrl(&ev, 'c') {
            break;
        }
        let mut k = key(&ev);
        if let Some(edit) = &mut input {
            match k {
                Some(Key::Esc) => input = None,
                Some(Key::Enter) => {
                    filter = edit.value.trim().to_owned();
                    rows = titles(&db, &filter, 0)?;
                    input = None;
                    page = 0;
                    pos = 0;
                }
                _ => edit.edit(ev),
            }
            continue;
        }
        if let Some(i) = clicked(&ev, &hits) {
            pos = i;
            k = Some(Key::Enter)
        }
        if let Event::Mouse(m) = ev {
            match m.kind {
                MouseEventKind::ScrollUp => k = Some(Key::Up),
                MouseEventKind::ScrollDown => k = Some(Key::Down),
                _ => {}
            }
        }
        match k {
            Some(Key::F(3)) => l.next_theme(),
            Some(Key::Esc | Key::Enter) if body.is_some() => body = None,
            Some(Key::Esc) if !filter.is_empty() => {
                filter.clear();
                page = 0;
                pos = 0;
                rows = titles(&db, "", 0)?;
            }
            Some(Key::Esc | Key::Char('q')) => break,
            Some(Key::Char('/')) if body.is_none() => input = Some(Editor::new(&filter)),
            Some(Key::Enter) if !rows.is_empty() => {
                body = Some(details(&db, &rows.get(pos).context("档案不存在")?.0)?);
                scroll = 0;
            }
            Some(
                code @ (Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Char('j' | 'k')),
            ) => {
                let up = matches!(code, Key::Up | Key::PageUp | Key::Char('k'));
                let step = if matches!(code, Key::PageUp | Key::PageDown) {
                    10
                } else {
                    1
                };
                if body.is_some() {
                    scroll = if up {
                        scroll.saturating_sub(step)
                    } else {
                        (scroll + step).min(max)
                    }
                } else if up && pos == 0 && page > 0 {
                    page -= 100;
                    rows = titles(&db, &filter, page)?;
                    pos = rows.len().min(100).saturating_sub(1)
                } else if !up && pos == 99 && rows.len() > 100 {
                    page += 100;
                    rows = titles(&db, &filter, page)?;
                    pos = 0
                } else if up {
                    pos = pos.saturating_sub(step)
                } else {
                    pos = (pos + step).min(rows.len().min(100).saturating_sub(1))
                }
            }
            _ => {}
        }
    }
    Ok(())
}
