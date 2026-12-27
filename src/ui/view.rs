use super::{
    action::{Input, Menu, Overlay, Sheet},
    icons,
    paint::{fit, head, offset, safe, skip, Look},
    work::{array, field, App, Focus, Lens, Section},
    Key,
};
use ratatui::{
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Paragraph},
    Frame,
};
use serde_json::Value;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Copy)]
enum Tap {
    Menu(usize),
    Confirm(bool),
    Send(Key),
}

pub(super) struct Popup {
    classic: bool,
    inner: Rect,
    controls: Vec<(Rect, Tap)>,
}

impl Popup {
    pub fn new(classic: bool) -> Self {
        Self {
            classic,
            inner: Rect::default(),
            controls: vec![],
        }
    }
    fn bar(&mut self, f: &mut Frame, l: Look, y: u16, pairs: &[(&str, &str)]) {
        if self.classic {
            return l.bar(f, self.inner, y, pairs);
        }
        let row = head(skip(self.inner, y), 1);
        let targets = super::acropolis::overlay_hints(f, row, l, pairs, "");
        for (r, (name, _)) in targets.into_iter().zip(pairs) {
            let key = match *name {
                "Enter" => Key::Enter,
                "Esc" => Key::Esc,
                "o" => Key::Char('o'),
                "l" => Key::Char('l'),
                _ => continue,
            };
            self.controls.push((r, Tap::Send(key)));
        }
    }
    pub fn press(&self, mouse: crossterm::event::MouseEvent, overlay: &mut Overlay) -> Option<Key> {
        use crossterm::event::{MouseButton, MouseEventKind as Kind};
        let p = (mouse.column, mouse.row).into();
        if self.classic || !self.inner.contains(p) {
            return None;
        }
        match mouse.kind {
            Kind::ScrollUp => Some(Key::Up),
            Kind::ScrollDown => Some(Key::Down),
            Kind::Down(MouseButton::Left) => {
                let tap = self.controls.iter().find(|(r, _)| r.contains(p))?.1;
                match (tap, overlay) {
                    (Tap::Send(key), _) => Some(key),
                    (Tap::Menu(i), Overlay::Menu(m)) => {
                        m.pos = i;
                        Some(Key::Enter)
                    }
                    (Tap::Confirm(ok), Overlay::Sheet(s)) if s.confirm.is_some() => {
                        s.yes = ok;
                        Some(Key::Enter)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

pub(super) fn wrap(text: &str, width: u16) -> Vec<String> {
    if width == 0 {
        return vec![];
    }
    let mut lines = Vec::new();
    let last = (text.is_empty() || text.ends_with('\n')).then_some("");
    for paragraph in text.lines().chain(last) {
        let mut line = String::new();
        let mut used = 0;
        let width = usize::from(width);
        for word in safe(paragraph).split_inclusive(' ') {
            let len = word.trim_end().width();
            if len <= width && used + len > width {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            for c in word.chars() {
                let cols = c.width().unwrap_or_default();
                if used + cols > width && !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    used = 0;
                }
                line.push(c);
                used += cols;
            }
        }
        lines.push(line);
    }
    lines
}

pub(super) fn tail(text: &str, cols: u16) -> String {
    let text = safe(text);
    if text.width() <= usize::from(cols) {
        return text;
    }
    let mut remain = usize::from(cols.saturating_sub(1));
    let mut start = text.len();
    for (i, c) in text.char_indices().rev() {
        let w = c.width().unwrap_or_default();
        if w > remain {
            break;
        }
        remain -= w;
        start = i;
    }
    format!("…{}", &text[start..])
}

pub(super) fn label(l: Look, key: &str) -> &str {
    if l.en {
        return match key {
            "日期未知" => "Date unknown",
            "未分类" => "Uncategorized",
            "未关联路径" => "No linked path",
            "中心" => "Center",
            _ => key,
        };
    }
    match key {
        "level" => "级别",
        "year" => "年份",
        "contribution" => "分工",
        "equipment" => "设备",
        "observation" => "观测",
        "denied" => "无权限",
        "partial" => "未完成",
        "project" => "项目",
        "idea" => "灵感",
        "award" => "奖项",
        "paper" => "论文",
        "study" => "专题",
        "reading" => "文献",
        "book" => "图书",
        "map" => "导图",
        "exhibit" => "展品",
        "plan" => "预留",
        "experience" => "经历",
        "note" => "笔记",
        "achievement" => "成果",
        "experiment" => "实验",
        "discovery" => "发现",
        "file" => "文件",
        "incubating" => "孵化",
        "planned" => "立项",
        "active" => "活跃",
        "paused" => "搁置",
        "completed" => "完成",
        "archived" => "归档",
        "verified" => "已核实",
        "pending" => "待核实",
        "stale" => "待复核",
        "manual" => "手录",
        "filename" => "文件名",
        "model" => "推断",
        "ocr" => "OCR",
        "pdf" => "PDF",
        "index" => "正文",
        "text" => "摘录",
        "unknown" => "未知",
        "available" => "可用",
        "offline" => "离线",
        "missing" => "缺失",
        "indexed" => "已索引",
        "unindexed" => "正文未索引",
        "failed" => "提取失败",
        _ => key,
    }
}

pub(super) fn show_field<'a>(l: Look, r: &'a Value, k: &str) -> &'a str {
    label(l, field(r, k))
}

pub(super) fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "file" => icons::PAGE,
        "project" => icons::FOLDER,
        "award" => icons::TROPHY,
        "paper" => icons::SCROLL,
        "study" => icons::MICROSCOPE,
        "reading" => icons::OCR,
        "book" => icons::BOOKS,
        "map" => icons::BRAIN,
        "exhibit" => icons::PICTURE,
        "plan" => icons::COMPASS,
        "experience" => icons::CASE,
        "note" => icons::NOTE,
        "achievement" => icons::MEDAL,
        "experiment" => icons::FLASK,
        "idea" => icons::BULB,
        "discovery" => icons::TELESCOPE,
        _ => icons::DIVIDERS,
    }
}

fn status_style(l: Look, key: &str) -> Style {
    match key {
        "verified" | "available" | "indexed" | "completed" => l.good(),
        "pending" | "stale" | "offline" | "missing" | "failed" => l.warn(),
        _ => l.panel(),
    }
}

impl App<'_> {
    pub(super) fn title(&self, r: &Value) -> String {
        let title = field(r, "title");
        if self.demo() {
            title.replace(" · ", "")
        } else {
            title.to_owned()
        }
    }

    fn header(&self, f: &mut Frame, area: Rect) {
        let l = self.look;
        let total = if self.section == Section::Settings {
            self.settings().len()
        } else {
            self.rows.len()
        };
        let (pos, total) = self
            .desk
            .as_ref()
            .map(|d| d.position())
            .unwrap_or((self.pos, total));
        let page = format!("{}/{}", (pos + 1).min(total), total);
        let job = self
            .job
            .as_ref()
            .map(|j| format!("{}   ", j.label(l)))
            .or_else(|| self.worker.as_ref().map(|w| format!("{}   ", w.label(l))))
            .or_else(|| {
                self.desk
                    .as_ref()
                    .filter(|d| d.loading())
                    .map(|_| l.t("读取中   ", "Loading   ").to_owned())
            })
            .unwrap_or_default();
        let privacy = if self.demo() {
            l.t("只读", "READ ONLY")
        } else {
            l.t("本地 B", "LOCAL B")
        };
        let badge = if area.width >= 52 {
            " ✦ OLYMPUS "
        } else {
            ""
        };
        let right = format!("  {job}{privacy}   {page} ");
        let limit = area
            .width
            .saturating_sub((badge.width() + right.width() + 2) as u16);
        let name = fit(self.name, limit);
        let line = Line::from(vec![
            Span::styled(badge, l.badge()),
            Span::styled(format!("  {name}"), l.panel()),
            Span::styled(
                " ".repeat(usize::from(limit).saturating_sub(name.width()) + 2),
                l.panel(),
            ),
            Span::styled(job, l.gold()),
            Span::styled(privacy, l.good()),
            Span::styled(format!("   {page} "), l.soft()),
        ]);
        f.render_widget(Paragraph::new(line).style(l.panel()), area);
    }

    fn footer(&self, f: &mut Frame, area: Rect) {
        let l = self.look;
        if let Some(desk) = &self.desk {
            return desk.footer(f, area, l);
        }
        let mut hints = vec![];
        if self.busy() {
            hints.push(("x", l.t("取消", "Cancel")));
        }
        match self.focus {
            Focus::Nav => {
                hints.extend([("↑↓", l.t("选择", "Select")), ("Enter", l.t("进入", "Go"))])
            }
            Focus::Results if self.section == Section::Settings => {
                hints.push(("Enter", l.t("选择", "Select")));
                if l.color {
                    hints.push(("F3", l.t("主题", "Theme")));
                }
                hints.push(("p", l.t("目录", "Roots")));
            }
            Focus::Results if self.rows.is_empty() => {
                hints.push(("/", l.t("搜索", "Search")));
                if !self.demo() {
                    hints.push(("s", l.t("扫描", "Scan")));
                }
            }
            Focus::Results => {
                hints.extend([
                    ("/", l.t("搜索", "Search")),
                    (
                        "Enter",
                        if self.lens == Lens::Graph && self.pos > 0 {
                            l.t("展开", "Expand")
                        } else {
                            l.t("详情", "Details")
                        },
                    ),
                    ("F2", l.t("视图", "Views")),
                    ("F4", l.t("工具", "Tools")),
                ]);
                if self.record["originals"].as_u64().unwrap_or(0) > 0 {
                    hints.insert(2, ("f", l.t("原件", "Originals")));
                }
                if area.width >= 92 {
                    hints.push(("i", l.t("提问", "Ask")));
                }
                if !self.demo() && area.width >= 92 {
                    if !array(&self.record, "paths").is_empty()
                        || self.record["originals"].as_u64().is_some_and(|n| n > 0)
                    {
                        hints.push(("o", l.t("定位", "Locate")));
                    }
                    if self.record["suggestion"] == 1 {
                        hints.push(("g", l.t("审核", "Review")));
                    } else if array(&self.record, "paths").is_empty() {
                        hints.push(("g", l.t("交接", "MCP")));
                    }
                }
            }
            Focus::Detail => {
                hints.push(("↑↓", l.t("滚动", "Scroll")));
                if self.record["originals"].as_u64().unwrap_or(0) > 0 {
                    hints.push(("f", l.t("原件", "Originals")));
                }
                let files = array(&self.record, "files");
                let roots = array(&self.record, "roots");
                if self.record["suggestion"] == 1 {
                    hints.push(("g", l.t("审核", "Review")));
                }
                if self.record["originals"].as_u64().is_some_and(|n| n > 0)
                    || files.iter().any(|r| r["state"] == "available")
                    || roots.iter().any(|r| r["state"] != "offline")
                    || !array(&self.record, "paths").is_empty()
                {
                    hints.push(("o", l.t("定位", "Locate")));
                }
                if !self.demo()
                    && files.iter().any(|r| {
                        r["extraction_state"] != "indexed"
                            && matches!(
                                field(r, "media_type"),
                                "application/pdf" | "image/png" | "image/jpeg" | "image/bmp"
                            )
                    })
                {
                    hints.push(("c", l.t("识别", "OCR")));
                }
                if files.iter().any(|r| r["extraction_state"] == "indexed") {
                    hints.push(("v", l.t("正文", "Text")));
                }
                if !array(&self.record, "neighbors").is_empty() {
                    hints.push(("l", l.t("关联", "Links")));
                }
                if !files.is_empty()
                    || !roots.is_empty()
                    || !array(&self.record, "paths").is_empty()
                {
                    hints.push(("p", l.t("路径", "Paths")));
                }
            }
        }
        hints.push(("Esc", l.t("返回", "Back")));
        if area.width >= 76 {
            hints.push(("Tab", l.t("切区", "Focus")));
            hints.push(("Ctrl+P", l.t("命令", "Commands")));
        }
        if !self.demo() {
            hints.push(("F5", l.t("文件", "Files")));
            hints.push(("F6", l.t("最近", "Recent")));
        }
        hints.extend([("?", l.t("帮助", "Help")), ("q", l.t("退出", "Quit"))]);
        l.bar(f, area, 0, &hints);
    }

    fn sidebar(&self, f: &mut Frame, area: Rect) {
        let l = self.look;
        let split = area.height >= 19 && !self.kinds.is_empty();
        let nav = if split { head(area, 15) } else { area };
        let inner = l.box_in(
            f,
            nav,
            &format!("1  {}", l.t("导航", "Navigate")),
            self.focus == Focus::Nav,
        );
        let n = usize::from(inner.height);
        let start = offset(self.nav, self.sections.len(), n);
        let spaced = n >= self.sections.len() + 2;
        for (row, s) in self.sections.iter().skip(start).take(n).enumerate() {
            let i = start + row;
            let cursor = i == self.nav && self.focus == Focus::Nav;
            let active = self.section == *s;
            let y = if spaced {
                let extra = usize::from(self.featured.is_some());
                row + usize::from(n > self.sections.len() + 2)
                    + usize::from(i >= 3 + extra)
                    + usize::from(i >= 7 + extra)
            } else {
                row
            };
            let marker = if cursor {
                "▸"
            } else if active {
                "▌"
            } else {
                " "
            };
            let style = if cursor {
                l.selected()
            } else if active {
                l.gold()
            } else {
                l.panel()
            };
            let icon = if cursor || active { style } else { l.soft() };
            let label = Line::from(vec![
                Span::styled(format!(" {marker} "), style),
                Span::styled(s.icon(), icon),
                Span::styled(format!(" {}", self.section_name(*s)), style),
            ]);
            f.render_widget(
                Paragraph::new(label).style(style),
                head(skip(inner, y as u16), 1),
            );
        }
        if split {
            let stats = l.box_in(f, skip(area, nav.height), l.t("馆藏", "Collection"), false);
            let max = self.kinds[0].1;
            let digits = max.to_string().len();
            let w = if l.en { 11 } else { 5 };
            let bars = usize::from(stats.width).saturating_sub(w + digits + 7);
            let padding = u16::from(stats.height as usize >= self.kinds.len() + 2);
            for (i, (kind, num)) in self
                .kinds
                .iter()
                .take(usize::from(stats.height))
                .enumerate()
            {
                let size = (*num * bars).div_ceil(max);
                let key = fit(label(l, kind), w as u16);
                let lead = " ".repeat(w.saturating_sub(key.width()));
                let line = Line::from(vec![
                    Span::styled(format!(" {} {key}{lead} ", kind_icon(kind)), l.soft()),
                    Span::styled("━".repeat(size), if i == 0 { l.gold() } else { l.ice() }),
                    Span::styled("─".repeat(bars - size), l.rule()),
                    Span::styled(format!(" {num:>digits$}"), l.panel()),
                ]);
                f.render_widget(
                    Paragraph::new(line),
                    head(skip(stats, i as u16 + padding), 1),
                );
            }
        }
    }

    fn settings_view(&self, f: &mut Frame, area: Rect) {
        let l = self.look;
        let inner = l.box_in(
            f,
            area,
            &format!("2  {}", Section::Settings.label(l)),
            self.focus == Focus::Results,
        );
        let entries = self.settings();
        let n = usize::from(inner.height);
        let start = offset(self.pos, entries.len(), n);
        for (r, (label, _)) in entries.iter().skip(start).take(n).enumerate() {
            let selected = start + r == self.pos;
            let marker = if selected { "▸" } else { " " };
            l.text(
                f,
                inner,
                r as u16,
                &format!(" {marker}  {label}"),
                if selected { l.selected() } else { l.panel() },
            );
        }
        let row = entries.len() as u16;
        if !self.demo() && !self.roots.is_empty() {
            l.text(
                f,
                inner,
                row + 1,
                l.t("  索引目录", "  Indexed roots"),
                l.ice(),
            );
            for (i, (_, path)) in self
                .roots
                .iter()
                .take(usize::from(inner.height))
                .enumerate()
            {
                l.text(
                    f,
                    inner,
                    row + 2 + i as u16,
                    &format!("  {path}"),
                    l.panel(),
                );
            }
        }
    }

    fn records_view(&self, f: &mut Frame, area: Rect) {
        let l = self.look;
        if self.section == Section::Settings {
            self.settings_view(f, area);
            return;
        }
        let focused = self.focus == Focus::Results;
        let shelf = self.shelf();
        let featured = shelf && self.section == Section::Highlights;
        let total_column =
            shelf && !matches!(self.section, Section::Highlights | Section::Projects);
        let title = format!(
            "2  {}",
            if shelf {
                self.section_name(self.section)
            } else {
                self.lens.label(l)
            }
        );
        let inner = l.box_in(f, area, &title, focused);
        let total = self.rows.len();
        let mut list = inner;
        if !self.query.is_empty() {
            l.text(f, inner, 0, &format!(" / {}", self.query), l.gold());
            list = skip(inner, 1);
        }
        if self.rows.is_empty() {
            let (msg, action) =
                if self.query.is_empty() && self.section == Section::Home && !self.demo() {
                    (
                        l.t("暂无档案", "No records"),
                        l.t("r 登记项目   n 新建档案", "r Register   n New"),
                    )
                } else {
                    (
                        l.t("没有匹配项", "No matches"),
                        l.t("/ 搜索   Esc 返回", "/ Search   Esc Back"),
                    )
                };
            let row = list.height.saturating_sub(3) / 2;
            l.text(f, list, row, &format!("  {msg}"), l.gold());
            l.text(f, list, row + 2, &format!("  {action}"), l.panel());
            return;
        }
        let width = usize::from(list.width);
        let prefix = 6;
        let left = if width < 32 {
            0
        } else if self.lens == Lens::Timeline || l.en {
            12
        } else {
            7
        };
        let right = if width < 42 || (f.area().width < 120 && self.focus == Focus::Detail) {
            0
        } else {
            match self.lens {
                _ if featured => 12,
                _ if total_column => 8,
                Lens::Tree => (width / 3)
                    .min(30)
                    .min(width.saturating_sub(left + prefix + 19)),
                Lens::Graph => (width / 3).min(24),
                Lens::Museum | Lens::Timeline => {
                    if l.en {
                        14
                    } else {
                        11
                    }
                }
            }
        };
        let middle = width.saturating_sub(left + right + prefix);
        let mut draw =
            |row: u16, marker: &str, first: &str, name: &str, extra: &str, styles: [Style; 3]| {
                let mut parts = vec![Span::styled(marker, styles[0])];
                for (s, w, st) in [
                    (first, left, styles[0]),
                    (name, middle, styles[1]),
                    (extra, right, styles[2]),
                ] {
                    if w == 0 {
                        continue;
                    }
                    let value = fit(s, w.saturating_sub(1) as u16);
                    let pad = " ".repeat(w.saturating_sub(value.width()));
                    parts.push(Span::styled(format!("{value}{pad}"), st));
                }
                f.render_widget(
                    Paragraph::new(Line::from(parts)).style(styles[1]),
                    head(skip(list, row), 1),
                );
            };
        let (first, last) = match self.lens {
            _ if featured => (l.t("编号", "Code"), l.t("领域", "Field")),
            _ if total_column => (l.t("类型", "Type"), l.t("原件", "Files")),
            Lens::Tree => (l.t("类型", "Type"), l.t("路径", "Path")),
            Lens::Museum => (l.t("类型", "Type"), l.t("主题", "Theme")),
            Lens::Timeline => (l.t("日期", "Date"), l.t("事件", "Event")),
            Lens::Graph => (l.t("类型", "Type"), l.t("关系", "Relation")),
        };
        let top = usize::from(list.height >= 4);
        if top > 0 {
            let icon = match self.lens {
                _ if shelf => self.section.icon(),
                Lens::Tree => icons::DIVIDERS,
                Lens::Museum => icons::PICTURE,
                Lens::Timeline => icons::CLOCK,
                Lens::Graph => icons::LINK,
            };
            draw(
                0,
                &format!("   {icon} "),
                first,
                l.t("名称", "Name"),
                last,
                [l.strip(); 3],
            );
        }
        let visible = usize::from(list.height).saturating_sub(top);
        let start = offset(self.pos, total, visible);
        for (i, r) in self.rows.iter().skip(start).take(visible).enumerate() {
            let n = start + i;
            let selected = n == self.pos;
            let (first, extra) = match self.lens {
                _ if featured => (field(r, "mark"), field(r, "caption").to_owned()),
                _ if total_column => (
                    show_field(l, r, "kind"),
                    r["originals"]
                        .as_u64()
                        .filter(|n| *n > 0)
                        .map(|n| n.to_string())
                        .unwrap_or_default(),
                ),
                Lens::Tree => (
                    show_field(l, r, "kind"),
                    tail(field(r, "path"), right.saturating_sub(1) as u16),
                ),
                Lens::Museum => (
                    show_field(l, r, "kind"),
                    show_field(l, r, "theme").to_owned(),
                ),
                Lens::Timeline => (
                    match field(r, "date_value") {
                        "" => l.t("日期未知", "Unknown"),
                        d => d,
                    },
                    show_field(l, r, "event").to_owned(),
                ),
                Lens::Graph => (
                    show_field(l, r, "kind"),
                    show_field(l, r, "detail").to_owned(),
                ),
            };
            let branch = match self.lens {
                Lens::Graph if n > 0 && n + 1 == total => "└─ ",
                Lens::Graph if n > 0 => "├─ ",
                _ => "",
            };
            let name = match r["source_title"].as_str() {
                Some(original) => original.to_owned(),
                None => format!("{branch}{}", self.title(r)),
            };
            let cursor = if selected { "▸" } else { " " };
            let icon = icons::ALL
                .iter()
                .copied()
                .find(|i| *i == field(r, "symbol"))
                .unwrap_or_else(|| kind_icon(field(r, "kind")));
            let marker = format!(" {cursor} {icon} ");
            let styles = if selected && focused {
                [l.cursor(), l.selected(), l.selected()]
            } else if selected {
                [l.gold(); 3]
            } else {
                let kind_style = match field(r, "kind") {
                    "award" => l.gold(),
                    "project" => l.ice(),
                    "idea" | "experiment" => l.good(),
                    _ => l.soft(),
                };
                [kind_style, l.panel(), l.soft()]
            };
            draw((i + top) as u16, &marker, first, &name, &extra, styles);
        }
    }

    fn detail_view(&mut self, f: &mut Frame, area: Rect) {
        let r = &self.record;
        let l = self.look;
        let active = self.focus == Focus::Detail;
        let inner = l.box_in(f, area, l.t("3  档案", "3  Record"), active);
        if r.is_null() {
            return;
        }
        let mut lines = Vec::new();
        let mut add = |text: &str, style| {
            for part in wrap(text, inner.width.saturating_sub(2)) {
                lines.push((format!(" {part}"), style));
            }
        };
        add(&self.title(r), l.gold());
        if let Some(selected) = self
            .rows
            .get(self.pos)
            .and_then(|row| row["source_title"].as_str())
        {
            add(selected, l.ice());
        }
        let designation = r["number"]
            .as_i64()
            .map(|n| format!("Project {n:02}"))
            .unwrap_or_else(|| field(r, "prefix").to_owned());
        let version = field(r, "version");
        if !designation.is_empty() || !version.is_empty() {
            add(format!("{designation}   {version}").trim(), l.soft());
        }
        let summary = field(r, "summary");
        if !summary.is_empty() {
            add(summary, l.panel());
        }
        let tags = array(r, "tags")
            .iter()
            .filter_map(Value::as_str)
            .map(|s| format!("#{s}"))
            .collect::<Vec<_>>();
        if !tags.is_empty()
            && self
                .featured
                .as_ref()
                .is_none_or(|(id, _, _)| id != self.id())
        {
            add(&tags.join("  "), l.ice());
        }
        let aliases = array(r, "aliases")
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        if !aliases.is_empty() && !self.shelf() {
            add(
                &format!("{}  {}", l.t("别名", "Aliases"), aliases.join("  ")),
                l.soft(),
            );
        }
        if matches!(field(r, "status"), "paused" | "archived" | "pending")
            || (!self.shelf() && !matches!(field(r, "kind"), "file" | "award" | "plan"))
        {
            add(
                show_field(l, r, "status"),
                status_style(l, field(r, "status")),
            );
        }
        let evidence = array(r, "evidence");
        let neighbors = array(r, "neighbors");
        let files = array(r, "files");
        let events = array(r, "events");
        let roots = array(r, "roots");
        let section = |name: &str| {
            let count = usize::from(inner.width).saturating_sub(name.width() + 4);
            format!("{name}  {}", "─".repeat(count))
        };
        if let Some(count) = r["originals"].as_u64().filter(|n| *n > 0) {
            add("", l.panel());
            add(
                &section(&format!("{}  {count}", l.t("原件", "Originals"))),
                l.ice(),
            );
            for sample in array(r, "samples") {
                add(
                    &fit(field(sample, "title"), inner.width.saturating_sub(2)),
                    l.panel(),
                );
            }
        }
        let shared = evidence.len() > 1
            && evidence.iter().all(|e| {
                e["review_state"] == "verified"
                    && e["origin"] == "manual"
                    && e["conflict"] != 1
                    && e["conflict"] != true
            });
        if !evidence.is_empty() {
            add("", l.panel());
            let heading = l.t("证据", "Evidence");
            if shared {
                let state = l.t("手录  已核实", "Manual  Verified");
                let width =
                    usize::from(inner.width).saturating_sub(heading.width() + state.width() + 6);
                add(
                    &format!("{heading}  {}  {state}", "─".repeat(width)),
                    l.ice(),
                );
            } else {
                add(&section(heading), l.ice());
            }
        }
        for e in evidence {
            let conflict = e["conflict"] == 1 || e["conflict"] == true;
            let key = show_field(l, e, "field");
            let mark = if conflict {
                l.t("冲突  ", "Conflict  ")
            } else {
                ""
            };
            add(
                &format!("{mark}{key}  {}", field(e, "value")),
                if conflict { l.warn() } else { l.panel() },
            );
            let review = field(e, "review_state");
            let origin = show_field(l, e, "origin");
            let locator = field(e, "locator");
            let file_id = field(e, "file_id");
            let path = files
                .iter()
                .find(|v| field(v, "id") == file_id)
                .map_or("", |v| field(v, "path"));
            let name = path.rsplit(['/', '\\']).next().unwrap_or("");
            let fields = [label(l, review), origin, name, locator];
            let source = if shared { &fields[2..] } else { &fields[..] };
            let line = source
                .iter()
                .copied()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("  ");
            if !line.is_empty() {
                add(
                    &format!("  {line}"),
                    if shared {
                        l.soft()
                    } else {
                        status_style(l, review)
                    },
                );
            }
        }
        if !neighbors.is_empty() {
            add("", l.panel());
            add(&section(l.t("关联", "Links")), l.ice());
        }
        for n in neighbors {
            let arrow = if field(n, "direction") == "in" {
                "←"
            } else {
                "→"
            };
            add(
                &format!("{arrow} {}  {}", field(n, "relation"), self.title(n)),
                l.panel(),
            );
        }
        let paths = array(r, "paths");
        if !files.is_empty() || !roots.is_empty() || !paths.is_empty() {
            add("", l.panel());
            add(&section(l.t("来源", "Sources")), l.ice());
        }
        for file in files {
            let state = field(file, "state");
            let extraction = field(file, "extraction_state");
            let path = field(file, "path");
            add(path, l.panel());
            if state != "available" {
                add(label(l, state), l.warn());
            }
            if file["method"].is_string() {
                add(
                    &format!(
                        "{}  {} {}   {}",
                        field(file, "method").to_uppercase(),
                        file["pages"],
                        l.t("页", "pages"),
                        l.t("待核实", "Pending")
                    ),
                    l.soft(),
                );
            }
            if extraction != "indexed" {
                add(
                    if extraction == "failed" {
                        label(l, extraction)
                    } else {
                        l.t("正文未索引", "Body not indexed")
                    },
                    if extraction == "failed" {
                        l.warn()
                    } else {
                        l.soft()
                    },
                );
            }
        }
        for path in paths
            .iter()
            .filter(|p| !roots.iter().any(|v| v["path"] == p["path"]))
        {
            add(
                &tail(field(path, "path"), inner.width.saturating_sub(2)),
                l.soft(),
            );
        }
        for root in roots {
            add(field(root, "path"), l.panel());
            if matches!(field(root, "state"), "offline" | "denied" | "partial") {
                add(show_field(l, root, "state"), l.warn());
            }
        }
        if !events.is_empty() {
            add("", l.panel());
            add(&section(l.t("事件", "Events")), l.ice());
        }
        for e in events {
            let date = match field(e, "date_value") {
                "" | "unknown" => l.t("日期未知", "Date unknown"),
                d => d,
            };
            add(
                &format!("{date}    {}", show_field(l, e, "kind")),
                l.panel(),
            );
        }
        let gap = match self.lens {
            Lens::Tree
                if files.is_empty()
                    && roots.is_empty()
                    && paths.is_empty()
                    && r["originals"] == 0
                    && !self.shelf() =>
            {
                Some(l.t("未关联文件", "No linked file"))
            }
            Lens::Graph if neighbors.is_empty() => Some(l.t("无已确认关联", "No confirmed links")),
            Lens::Timeline if events.is_empty() => Some(l.t("日期未知", "Date unknown")),
            _ => None,
        };
        if let Some(reason) = gap {
            add("", l.panel());
            add(reason, l.soft());
        }
        let rows = usize::from(inner.height);
        let visible = if lines.len() > rows {
            rows.saturating_sub(1)
        } else {
            rows
        };
        let max = lines.len().saturating_sub(visible).min(u16::MAX as usize) as u16;
        self.scroll = self.scroll.min(max);
        for (row, (text, style)) in lines
            .iter()
            .skip(self.scroll as usize)
            .take(visible)
            .enumerate()
        {
            l.text(f, inner, row as u16, text, *style);
        }
        if max > 0 {
            l.text(
                f,
                inner,
                visible as u16,
                &format!(
                    " ↑↓  {} / {}",
                    usize::from(self.scroll) + visible,
                    lines.len()
                ),
                l.soft(),
            );
        }
    }

    fn render_menu(f: &mut Frame, area: Rect, l: Look, menu: &Menu, popup: &mut Popup) {
        let matches = menu.matches();
        let top = if menu.filter.is_some() { 2 } else { 0 };
        let height = top + 4 + (menu.items.len().min(14) as u16);
        let inner = l.popup(f, area, &menu.title, 72, height);
        popup.inner = inner;
        if let Some(editor) = &menu.filter {
            editor.draw(f, inner, 0, l);
        }
        let list = skip(head(inner, inner.height.saturating_sub(1)), top);
        let visible = usize::from(list.height);
        let start = offset(menu.pos, matches.len(), visible);
        if matches.is_empty() {
            l.text(f, list, 0, l.t("没有匹配项", "No matches"), l.soft());
        }
        for (i, &index) in matches.iter().skip(start).take(visible).enumerate() {
            popup
                .controls
                .push((head(skip(list, i as u16), 1), Tap::Menu(start + i)));
            let active = start + i == menu.pos;
            let marker = if active { "▸" } else { " " };
            let text = format!(" {marker}  {}", menu.items[index].0);
            l.text(
                f,
                list,
                i as u16,
                &text,
                if active { l.selected() } else { l.panel() },
            );
        }
        popup.bar(
            f,
            l,
            inner.height.saturating_sub(1),
            &[
                ("Enter", l.t("选择", "Select")),
                ("Esc", l.t("返回", "Back")),
            ],
        );
    }

    fn render_sheet(f: &mut Frame, area: Rect, l: Look, s: &mut Sheet, popup: &mut Popup) {
        let width = area.width.min(88).saturating_sub(4);
        let lines: Vec<_> = s.lines.iter().flat_map(|text| wrap(text, width)).collect();
        let footer = if s.confirm.is_some() { 2 } else { 1 };
        let height = (lines.len().min(20) as u16 + footer + 3).clamp(7, 24);
        let inner = l.popup(f, area, &s.title, 88, height);
        popup.inner = inner;
        let n = inner.height.saturating_sub(footer);
        let max = lines
            .len()
            .saturating_sub(usize::from(n))
            .min(u16::MAX as usize) as u16;
        s.scroll = s.scroll.min(max);
        for (i, line) in lines
            .iter()
            .skip(usize::from(s.scroll))
            .take(usize::from(n))
            .enumerate()
        {
            l.text(f, inner, i as u16, line, l.panel());
        }
        let count = format!(
            "{} / {}",
            (usize::from(s.scroll) + usize::from(n)).min(lines.len()),
            lines.len()
        );
        if let Some(action) = &s.confirm {
            use super::action::Confirm;
            let choose =
                |label, active| Span::styled(label, if active { l.selected() } else { l.panel() });
            let accept = if popup.classic {
                l.t(" 确认 ", " Confirm ")
            } else {
                match action {
                    Confirm::Register(_) => l.t(" 登记 ", " Register "),
                    Confirm::Scan(_) => l.t(" 开始扫描 ", " Scan "),
                    Confirm::ClearText(_) => l.t(" 清除正文 ", " Clear text "),
                    Confirm::Remove(_) => l.t(" 移除索引 ", " Remove index "),
                    Confirm::Move(_) => l.t(" 移动 ", " Move "),
                    Confirm::Model(_) => l.t(" 发送到本机 ", " Send locally "),
                    Confirm::Share(_) => l.t(" 允许一次 ", " Allow once "),
                    _ => l.t(" 确认 ", " Confirm "),
                }
            };
            let cancel = l.t(" 取消 ", " Cancel ");
            let bar = head(skip(inner, n), 1);
            let tap = |x: u16, t: &str| {
                Rect::new(bar.x + x, bar.y, t.width() as u16, 1).intersection(bar)
            };
            popup.controls.push((tap(0, cancel), Tap::Confirm(false)));
            let accept_rect = tap(cancel.width() as u16 + 3, accept);
            if accept_rect.width == accept.width() as u16 {
                popup.controls.push((accept_rect, Tap::Confirm(true)));
            }
            let buttons = Line::from(vec![
                choose(cancel, !s.yes),
                Span::raw("   "),
                choose(accept, s.yes),
            ]);
            f.render_widget(Paragraph::new(buttons), head(skip(inner, n), 1));
            if popup.classic {
                popup.bar(
                    f,
                    l,
                    n + 1,
                    &[
                        ("←→", l.t("选择", "Select")),
                        ("Enter", l.t("提交", "Apply")),
                    ],
                );
            } else {
                l.text(f, inner, n + 1, &count, l.soft());
            }
        } else if s.locate {
            popup.bar(
                f,
                l,
                n,
                &[("o", l.t("定位", "Locate")), ("Esc", l.t("返回", "Back"))],
            );
        } else if !s.links.is_empty() {
            popup.bar(
                f,
                l,
                n,
                &[
                    ("l", l.t("引用档案", "Citations")),
                    ("Esc", l.t("返回", "Back")),
                ],
            );
        } else {
            popup.bar(f, l, n, &[("Esc", l.t("返回", "Back")), ("↑↓", &count)]);
        }
    }

    pub fn draw(&mut self, f: &mut Frame) {
        let l = self.look;
        let area = f.area();
        f.render_widget(Block::default().style(l.base()), area);
        self.header(f, head(area, 1));
        if area.height < 3 {
            return;
        }
        let inline = matches!(
            &self.overlay,
            Overlay::Input {
                action: Input::Query | Input::Question | Input::DeskSearch,
                ..
            }
        );
        let bottom = if inline || (area.height >= 10 && !self.message.is_empty()) {
            2
        } else {
            1
        };
        let body = skip(head(area, area.height - bottom), 1);
        let foot = skip(area, area.height - bottom);
        if let Some(desk) = &mut self.desk {
            desk.draw(f, body, l);
        } else if area.width < 80 {
            match self.focus {
                Focus::Nav => self.sidebar(f, body),
                Focus::Results => self.records_view(f, body),
                Focus::Detail => self.detail_view(f, body),
            }
        } else {
            let drawer = area.width < 120 && self.focus == Focus::Detail;
            let left = if drawer {
                0
            } else if l.en {
                23
            } else {
                20
            };
            let right = if drawer {
                area.width * 11 / 20
            } else if area.width >= 120 && !self.record.is_null() {
                area.width * 2 / 5
            } else {
                0
            };
            if left > 0 {
                self.sidebar(
                    f,
                    Rect {
                        width: left,
                        ..body
                    },
                );
            }
            self.records_view(
                f,
                Rect::new(
                    body.x + left,
                    body.y,
                    body.width - left - right,
                    body.height,
                ),
            );
            if right > 0 {
                self.detail_view(
                    f,
                    Rect::new(body.right() - right, body.y, right, body.height),
                );
            }
        }
        self.draw_overlay(f, body, foot, inline);
    }

    pub(super) fn draw_overlay(&mut self, f: &mut Frame, body: Rect, foot: Rect, inline: bool) {
        let l = self.look;
        let bottom = foot.height;
        self.popup.controls.clear();
        self.popup.inner = Rect::default();
        if !inline && !matches!(self.overlay, Overlay::None) {
            f.buffer_mut().set_style(body, l.shade());
        }
        match &mut self.overlay {
            Overlay::None => {
                if bottom == 2 {
                    l.text(f, foot, 0, &self.message, l.soft());
                }
                self.footer(f, skip(foot, bottom - 1));
            }
            Overlay::Menu(menu) => Self::render_menu(f, body, l, menu, &mut self.popup),
            Overlay::Sheet(s) => Self::render_sheet(f, body, l, s, &mut self.popup),
            Overlay::Fun(i) => l.fun(f, body, *i),
            Overlay::Input {
                title,
                hint,
                editor,
                ..
            } => {
                let inner = if inline {
                    foot
                } else {
                    let height = if hint.is_empty() { 5 } else { 8 };
                    l.popup(f, body, title, 80, height)
                };
                editor.draw(f, inner, 0, l);
                for (row, line) in wrap(hint, inner.width)
                    .iter()
                    .take(usize::from(inner.height.saturating_sub(3)))
                    .enumerate()
                {
                    l.text(f, inner, row as u16 + 2, line, l.soft());
                }
                self.popup.inner = inner;
                self.popup.bar(
                    f,
                    l,
                    inner.height.saturating_sub(1),
                    &[
                        (
                            "Enter",
                            if inline {
                                title.as_str()
                            } else {
                                l.t("确定", "Apply")
                            },
                        ),
                        ("Esc", l.t("取消", "Cancel")),
                    ],
                );
            }
        }
    }
}
