use super::*;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Grid {
    pub top: Rect,
    pub cpu: Rect,
    pub memory: Rect,
    pub io: Rect,
    pub summary: Rect,
    pub nav: Rect,
    pub main: Rect,
    pub detail: Rect,
    pub events: Rect,
    pub bottom: Rect,
}

impl Grid {
    pub fn new(area: Rect, focus: Zone, home: bool) -> Self {
        let Rect {
            x,
            y,
            width: w,
            height: h,
        } = area;
        let mut g = Self {
            top: Rect::new(x, y, w, h.min(1)),
            bottom: Rect::new(x, y + h.saturating_sub(1), w, h.min(1)),
            ..Default::default()
        };
        if h < 3 || w < 8 {
            return g;
        }
        let body = Rect::new(x, y + 1, w, h - 2);
        if w < 80 || h < 22 {
            match focus {
                Zone::Nav => g.nav = body,
                Zone::Side => g.detail = body,
                Zone::Feed if home => g.events = body,
                _ => g.main = body,
            }
            return g;
        }
        let wide = w >= 114;
        let top = if !home {
            0
        } else if w < 96 || h < 26 {
            2
        } else if h < 31 {
            6
        } else {
            7
        };
        if top == 2 {
            g.summary = Rect::new(x, y + 1, w, top);
        } else if top > 2 {
            let a = w * 42 / 100;
            let b = w * 27 / 100;
            g.cpu = Rect::new(x, y + 1, a, top);
            g.memory = Rect::new(x + a, y + 1, b, top);
            g.io = Rect::new(x + a + b, y + 1, w - a - b, top);
        }
        let left = if wide {
            20
        } else if w >= 96 || focus == Zone::Nav {
            15
        } else {
            0
        };
        let right = if wide {
            w * 32 / 100
        } else if w >= 96 || focus == Zone::Side {
            27
        } else {
            0
        };
        let nr = h - 2 - top;
        let foot = if !home {
            0
        } else if h >= 31 {
            8
        } else {
            6
        };
        let middle = nr - foot;
        let start = y + 1 + top;
        if left > 0 {
            g.nav = Rect::new(x, start, left, nr);
        }
        g.main = Rect::new(x + left, start, w - left - right, middle);
        if right > 0 {
            g.detail = Rect::new(x + w - right, start, right, middle);
        }
        if foot > 0 {
            g.events = Rect::new(x + left, start + middle, w - left, foot);
        }
        g
    }
}

pub(super) fn part(area: Rect, x: u16, y: u16, w: u16, h: u16) -> Rect {
    Rect::new(
        area.x + x.min(area.width),
        area.y + y.min(area.height),
        w.min(area.width.saturating_sub(x)),
        h.min(area.height.saturating_sub(y)),
    )
}
pub(super) fn cell(f: &mut Frame, area: Rect, x: u16, y: u16, w: u16, s: &str, style: Style) {
    let r = part(area, x, y, w, 1);
    if !r.is_empty() {
        f.render_widget(Span::styled(fit(s, r.width), style), r);
    }
}
pub(super) fn line(f: &mut Frame, area: Rect, y: u16, style: Style) {
    let r = part(area, 0, y, area.width, 1);
    if !r.is_empty() {
        f.buffer_mut().set_style(r, style);
    }
}
pub(super) fn fill(f: &mut Frame, r: Rect, style: Style) {
    if !r.is_empty() {
        f.render_widget(Block::default().style(style), r);
    }
}
pub(super) fn path(text: &str, w: u16) -> String {
    if text.width() <= w as usize {
        return text.into();
    }
    if w < 4 {
        return fit(text, w);
    }
    let before = (w / 5).min(14);
    let left = fit(text, before);
    let available = usize::from(w).saturating_sub(left.width() + 1);
    let mut start = text.len();
    let mut len = 0;
    for (i, c) in text.char_indices().rev() {
        let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if len + cw > available {
            break;
        }
        start = i;
        len += cw;
    }
    format!("{}…{}", left.trim_end_matches('…'), &text[start..])
}
pub(super) fn status(l: Look, v: &str) -> &str {
    match v {
        "pending" => l.t("材料组", "Group"),
        "missing" => l.t("不可用", "Missing"),
        "incubating" => l.t("酝酿中", "Incubating"),
        "active" => l.t("进行中", "Active"),
        "paused" => l.t("暂停", "Paused"),
        "completed" => l.t("完成", "Done"),
        "planned" => l.t("计划", "Planned"),
        "archived" => l.t("归档", "Archived"),
        _ => v,
    }
}
pub(super) fn elapsed(s: &Value, l: Look) -> String {
    let Some(then) = s.as_i64() else {
        return String::new();
    };
    let delta = (chrono::Local::now().timestamp() - then).max(0);
    match delta {
        0..60 => l.t("刚刚", "now").into(),
        60..3600 => format!("{:02}m", delta / 60),
        3600..86400 => format!("{:02}h", delta / 3600),
        _ => format!("{}d", delta / 86400),
    }
}

pub(in crate::ui) fn hints(
    f: &mut Frame,
    area: Rect,
    l: Look,
    pairs: &[(&str, &str)],
    note: &str,
) -> [Rect; 2] {
    let mut targets = [Rect::default(); 2];
    if area.is_empty() {
        return targets;
    }
    f.render_widget(ratatui::widgets::Clear, area);
    fill(f, area, l.strip());
    let mut x = 1;
    let accent = l
        .strip()
        .fg(l.gold().fg.unwrap_or_default())
        .remove_modifier(Modifier::BOLD);
    let muted = l
        .strip()
        .fg(l.soft().fg.unwrap_or_default())
        .remove_modifier(Modifier::BOLD);
    for (target, (key, name)) in targets.iter_mut().zip(pairs) {
        let k = key.width() as u16;
        let n = name.width() as u16;
        if x + k + n + 1 > area.width {
            break;
        }
        *target = part(area, x - 1, 0, k + n + 3, 1);
        cell(f, area, x, 0, k, key, accent);
        cell(f, area, x + k + 1, 0, n, name, muted);
        x += k + n + 4;
    }
    let x = x.max(24);
    if !note.is_empty() && x + 6 < area.width {
        cell(
            f,
            area,
            x,
            0,
            area.width - x - 1,
            &path(note, area.width - x - 1),
            muted,
        );
    }
    targets
}

pub(super) fn stat_name(l: Look, i: usize) -> &'static str {
    [
        l.t("档案", "Records"),
        l.t("问题", "Studies"),
        l.t("原件", "Files"),
        l.t("成果", "Works"),
        l.t("暂停", "Paused"),
    ][i]
}

impl Deck<'_> {
    pub(super) fn visible_stats(&self) -> Vec<usize> {
        let h = Grid::new(self.size, Zone::Nav, self.view.page == Page::Home)
            .nav
            .height;
        if h < 15 {
            return vec![];
        }
        (0..self.stats.len())
            .filter(|&i| self.stats[i] > 0)
            .take(h.saturating_sub(13) as usize)
            .collect()
    }
    pub fn chrome(&mut self, f: &mut Frame, grid: Grid) {
        let l = self.old.look;
        let h = grid.top;
        self.hit(part(h, 0, 0, 12, 1), Hit::Act(Action::Home));
        fill(f, h, l.strip());
        cell(f, h, 0, 0, 12, " ✦ OLYMPUS  ", l.badge());
        cell(
            f,
            h,
            13,
            0,
            20,
            &format!("{:02} / {}", self.view.page.number(), self.view.page.en()),
            l.strip().fg(l.ice().fg.unwrap_or_default()),
        );
        if h.width > 47 {
            let status = if self.old.demo() {
                "DEMO"
            } else {
                self.old.name
            };
            cell(
                f,
                h,
                34,
                0,
                if h.width >= 90 {
                    (h.width / 2).saturating_sub(35)
                } else {
                    h.width.saturating_sub(45)
                },
                status,
                l.strip().fg(l.gold().fg.unwrap_or_default()),
            );
            let clock = chrono::Local::now().format("%H:%M:%S").to_string();
            cell(f, h, h.width.saturating_sub(10), 0, 8, &clock, l.strip());
        }
        if h.width >= 90 {
            let jobs = self.control.runner.busy();
            let summary = format!("{}  {}", l.t("任务", "Tasks"), jobs);
            let progress = self.old.job.as_ref().map(|j| j.label(l));
            let state = if jobs > 0 {
                summary.as_str()
            } else if let Some(label) = progress.as_deref() {
                label
            } else if self
                .old
                .watch
                .as_ref()
                .is_some_and(|w| w.scanning.load(Ordering::Relaxed))
            {
                l.t("索引中", "Indexing")
            } else if self.old.busy() {
                l.t("处理中", "Working")
            } else {
                l.t("本地", "local")
            };
            cell(
                f,
                h,
                h.width / 2,
                0,
                25,
                state,
                l.strip().fg(l.good().fg.unwrap_or_default()),
            );
        }
        if self.modal.is_some() || !matches!(self.old.overlay, Overlay::None) {
            fill(f, grid.bottom, l.strip());
            return;
        }
        let normal = [("/", l.t("查找", "Find")), ("?", l.t("帮助", "Help"))];
        let nav = [("Enter", l.t("进入", "Enter")), ("?", l.t("帮助", "Help"))];
        let filtered = [("Esc", l.t("清除", "Clear")), ("?", l.t("帮助", "Help"))];
        let detail = [("Esc", l.t("返回", "Back"))];
        let pairs: &[(&str, &str)] = if h.width < 26 {
            &normal[1..]
        } else if self.view.zone == Zone::Nav {
            &nav
        } else if self.view.page == Page::Search {
            &detail
        } else if !self.view.query.is_empty() {
            &filtered
        } else if self.view.zone == Zone::Side || self.view.page == Page::Detail {
            &detail
        } else {
            &normal
        };
        let note = if !self.old.message.is_empty() {
            self.old.message.clone()
        } else if self.view.zone == Zone::Nav {
            self.view.page.name(l).to_owned()
        } else {
            let r = self.current();
            let anchor = self.anchor();
            if anchor.is_empty() {
                field(r, "path").to_owned()
            } else {
                anchor
            }
        };
        let rects = hints(f, grid.bottom, l, pairs, &note);
        for (r, (name, _)) in rects.into_iter().zip(pairs) {
            let key = match *name {
                "Esc" => Key::Esc,
                "Enter" => Key::Enter,
                "/" => Key::Char('/'),
                _ => Key::Char('?'),
            };
            self.hit(r, Hit::Press(key));
        }
    }

    pub fn navigation(&mut self, f: &mut Frame, area: Rect) {
        if area.is_empty() {
            return;
        }
        let l = self.old.look;
        let inside = l.box_in(
            f,
            area,
            l.t("1 导航", "1 Navigate"),
            self.view.zone == Zone::Nav,
        );
        let start = offset(
            self.nav.min(PAGES.len() - 1),
            PAGES.len(),
            inside.height as usize,
        );
        for (pos, page) in PAGES
            .iter()
            .enumerate()
            .skip(start)
            .take(inside.height as usize)
        {
            let y = (pos - start) as u16;
            let active = *page == self.view.page;
            let focus = pos == self.nav && self.view.zone == Zone::Nav;
            let mark = if focus {
                "▸"
            } else if active {
                "▌"
            } else {
                " "
            };
            let style = if focus {
                l.selected()
            } else if active {
                l.gold()
            } else {
                l.panel()
            };
            if focus || active {
                line(f, inside, y, l.selected());
            }
            let style = if active {
                l.selected().fg(l.gold().fg.unwrap_or_default())
            } else {
                style
            };
            cell(
                f,
                inside,
                0,
                y,
                inside.width,
                &format!("{mark}{} {}", pos + 1, page.name(l)),
                style,
            );
            self.hit(part(inside, 0, y, inside.width, 1), Hit::Navigate(*page));
        }
        if inside.height >= 13 {
            cell(f, inside, 1, 10, inside.width, "WORKSPACE", l.ice());
            let mut y = 11;
            for (at, i) in self.visible_stats().into_iter().enumerate() {
                let n = self.stats[i];
                let label = stat_name(l, i);
                let on = self.view.zone == Zone::Nav && self.nav == PAGES.len() + at;
                if on {
                    line(f, inside, y, l.selected());
                }
                cell(
                    f,
                    inside,
                    0,
                    y,
                    inside.width,
                    &format!("{n:>6} {label}"),
                    if on { l.selected() } else { l.soft() },
                );
                self.hit(
                    part(inside, 0, y, inside.width, 1),
                    Hit::Act(Action::Stat(i)),
                );
                y += 1;
            }
            if self.old.featured.is_some() && y + 1 < inside.height {
                let title = self.old.section_name(Section::Highlights).to_owned();
                cell(
                    f,
                    inside,
                    1,
                    inside.height - 1,
                    inside.width,
                    &format!("{}  {}", icons::COMPASS, title),
                    l.gold(),
                );
                self.hit(
                    part(inside, 0, inside.height - 1, inside.width, 1),
                    Hit::Act(Action::Featured),
                );
            }
        }
    }
}
