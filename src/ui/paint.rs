use ratatui::{
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap},
    Frame,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Theme {
    Obsidian,
    Vellum,
    Aegean,
    Pine,
    Dusk,
    Amber,
}

struct Palette {
    zh: &'static str,
    en: &'static str,
    base: u32,
    panel: u32,
    text: u32,
    accent: u32,
    success: u32,
    warning: u32,
    muted: u32,
    border: u32,
    heading: u32,
    selection: u32,
    strip: u32,
}

impl Theme {
    fn palette(self) -> &'static Palette {
        match self {
            Self::Obsidian => &Palette {
                zh: "黑曜金",
                en: "Obsidian Gold",
                base: 0x0b0f14,
                panel: 0x111820,
                text: 0xdce5ef,
                accent: 0xd4aa62,
                success: 0x6ec5a0,
                warning: 0xdf7373,
                muted: 0x90a1b4,
                border: 0x3f5469,
                heading: 0x84c6dc,
                selection: 0x213e4e,
                strip: 0x1a2633,
            },
            Self::Vellum => &Palette {
                zh: "羊皮纸",
                en: "Vellum",
                base: 0xe7dcc4,
                panel: 0xf6efdc,
                text: 0x342e26,
                accent: 0x8b351f,
                success: 0x386444,
                warning: 0xa41f26,
                muted: 0x6f5c48,
                border: 0xaf9877,
                heading: 0x285659,
                selection: 0xe6d1a6,
                strip: 0xede1c5,
            },
            Self::Aegean => &Palette {
                zh: "爱琴海",
                en: "Aegean",
                base: 0xdce7f1,
                panel: 0xf4f8fd,
                text: 0x162d46,
                accent: 0x174d93,
                success: 0x176250,
                warning: 0xad3028,
                muted: 0x4e6681,
                border: 0x8aa4bb,
                heading: 0x16606f,
                selection: 0xc0daee,
                strip: 0xe0edf6,
            },
            Self::Pine => &Palette {
                zh: "松墨",
                en: "Pine",
                base: 0x071713,
                panel: 0x10241f,
                text: 0xdceee2,
                accent: 0xa2d2a3,
                success: 0xebc887,
                warning: 0xfc9180,
                muted: 0x94b5a7,
                border: 0x476b5c,
                heading: 0x8cd1ca,
                selection: 0x224739,
                strip: 0x18332b,
            },
            Self::Dusk => &Palette {
                zh: "暮紫",
                en: "Dusk",
                base: 0x181422,
                panel: 0x241f32,
                text: 0xf1e7f6,
                accent: 0xe8b4d0,
                success: 0x9ed7bb,
                warning: 0xff8b83,
                muted: 0xb1a4c8,
                border: 0x67577a,
                heading: 0xbcb9f5,
                selection: 0x493655,
                strip: 0x30283f,
            },
            Self::Amber => &Palette {
                zh: "琥珀",
                en: "Amber",
                base: 0x100e09,
                panel: 0x1e1912,
                text: 0xf3d59d,
                accent: 0xf4ac40,
                success: 0xccdb99,
                warning: 0xff896d,
                muted: 0xb29f7b,
                border: 0x786039,
                heading: 0xe5c183,
                selection: 0x4d3822,
                strip: 0x302615,
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Look {
    pub theme: Theme,
    pub en: bool,
    pub color: bool,
}

impl Look {
    pub fn new(no_color: bool, en: bool) -> Self {
        Self {
            en,
            color: !no_color,
            theme: Theme::Obsidian,
        }
    }

    pub fn t<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        if self.en {
            en
        } else {
            zh
        }
    }

    pub fn theme_name(self) -> &'static str {
        let p = self.theme.palette();
        self.t(p.zh, p.en)
    }

    pub fn next_theme(&mut self) {
        use clap::ValueEnum;
        if self.color {
            let themes = Theme::value_variants();
            self.theme = themes[(self.theme as usize + 1) % themes.len()];
        }
    }

    fn ink(self, fg: u32, bg: u32) -> Style {
        if self.color {
            Style::default()
                .fg(Color::from_u32(fg))
                .bg(Color::from_u32(bg))
        } else {
            Style::default()
        }
    }

    pub fn base(self) -> Style {
        let p = self.theme.palette();
        self.ink(p.text, p.base)
    }
    pub fn panel(self) -> Style {
        let p = self.theme.palette();
        self.ink(p.text, p.panel)
    }
    pub fn soft(self) -> Style {
        let p = self.theme.palette();
        self.ink(p.muted, p.panel)
    }
    pub fn gold(self) -> Style {
        let p = self.theme.palette();
        self.ink(p.accent, p.panel).add_modifier(Modifier::BOLD)
    }
    pub fn good(self) -> Style {
        let p = self.theme.palette();
        self.ink(p.success, p.panel)
    }
    pub fn warn(self) -> Style {
        let p = self.theme.palette();
        self.ink(p.warning, p.panel).add_modifier(Modifier::BOLD)
    }

    pub fn ice(self) -> Style {
        let p = self.theme.palette();
        self.ink(p.heading, p.panel)
    }
    pub fn rule(self) -> Style {
        let p = self.theme.palette();
        self.ink(p.border, p.panel)
    }
    pub fn shade(self) -> Style {
        let p = self.theme.palette();
        self.ink(p.muted, p.base)
            .remove_modifier(Modifier::BOLD | Modifier::REVERSED)
    }
    pub fn strip(self) -> Style {
        let p = self.theme.palette();
        self.ink(p.heading, p.strip).add_modifier(Modifier::BOLD)
    }
    pub fn badge(self) -> Style {
        if self.color {
            let p = self.theme.palette();
            self.ink(p.base, p.accent).add_modifier(Modifier::BOLD)
        } else {
            Style::default().add_modifier(Modifier::REVERSED)
        }
    }
    pub fn cursor(self) -> Style {
        if self.color {
            let p = self.theme.palette();
            self.ink(p.accent, p.selection).add_modifier(Modifier::BOLD)
        } else {
            self.selected()
        }
    }

    pub fn selected(self) -> Style {
        if self.color {
            let p = self.theme.palette();
            self.ink(p.text, p.selection).add_modifier(Modifier::BOLD)
        } else {
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        }
    }

    pub fn box_in(self, f: &mut Frame, area: Rect, title: &str, active: bool) -> Rect {
        let border = if active { self.gold() } else { self.rule() };
        let heading = if active { self.badge() } else { self.ice() };
        let b = Block::default()
            .style(self.panel())
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(border)
            .title(Span::styled(
                format!(" {} ", fit(title, area.width.saturating_sub(4))),
                heading,
            ));
        let inner = b.inner(area);
        f.render_widget(b, area);
        inner
    }

    pub fn popup(self, f: &mut Frame, area: Rect, title: &str, w: u16, h: u16) -> Rect {
        let w = w.min(area.width);
        let h = h.min(area.height);
        let bounds = Rect::new(
            area.x + (area.width - w) / 2,
            area.y + (area.height - h) / 2,
            w,
            h,
        );
        f.render_widget(Clear, bounds);
        let inner = self.box_in(f, bounds, title, true);
        if inner.width > 8 {
            Rect::new(inner.x + 1, inner.y, inner.width - 2, inner.height)
        } else {
            inner
        }
    }

    pub fn text(self, f: &mut Frame, area: Rect, row: u16, text: &str, style: Style) {
        if row < area.height {
            let line = Rect::new(area.x, area.y + row, area.width, 1);
            f.render_widget(Paragraph::new(fit(text, area.width)).style(style), line);
        }
    }

    pub fn bar(self, f: &mut Frame, area: Rect, row: u16, pairs: &[(&str, &str)]) {
        if row >= area.height {
            return;
        }
        let mut spans = vec![];
        let mut space = usize::from(area.width);
        for (key, label) in pairs {
            let width = key.width() + label.width() + 4;
            if width > space {
                continue;
            }
            spans.push(Span::styled(format!(" {key} "), self.badge()));
            spans.push(Span::styled(format!(" {label} "), self.base()));
            space -= width;
        }
        let line = Rect::new(area.x, area.y + row, area.width, 1);
        f.render_widget(Paragraph::new(Line::from(spans)).style(self.base()), line);
    }

    pub fn fun(self, f: &mut Frame, area: Rect, index: usize) {
        let inner = self.popup(f, area, self.t("另一种解释", "Another explanation"), 74, 12);
        let (en, zh) = crate::brand::FUN[index];
        let body = vec![
            Line::raw(""),
            Line::styled(en, self.gold()),
            Line::raw(""),
            Line::styled(zh, self.panel()),
        ];
        f.render_widget(
            Paragraph::new(body)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: false }),
            head(inner, inner.height.saturating_sub(1)),
        );
        self.bar(
            f,
            inner,
            inner.height.saturating_sub(1),
            &[
                ("←/→", self.t("切换", "Switch")),
                ("Esc", self.t("返回", "Back")),
            ],
        );
    }
}

pub(super) fn head(rect: Rect, h: u16) -> Rect {
    Rect {
        height: h.min(rect.height),
        ..rect
    }
}

pub(super) fn skip(rect: Rect, rows: u16) -> Rect {
    let n = rows.min(rect.height);
    Rect::new(rect.x, rect.y + n, rect.width, rect.height - n)
}

pub(super) fn offset(pos: usize, count: usize, visible: usize) -> usize {
    pos.saturating_sub(visible / 2)
        .min(count.saturating_sub(visible))
}

// 索引文本、标题和路径均不可信。
pub(super) fn safe(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) fn fit(s: &str, cols: u16) -> String {
    if cols == 0 {
        return String::new();
    }
    let s = safe(s);
    let width = usize::from(cols);
    if s.width() <= width {
        return s;
    }
    let mut left = width - 1;
    let mut out = String::new();
    for c in s.chars() {
        let w = c.width().unwrap_or_default();
        if w > left {
            break;
        }
        out.push(c);
        left -= w;
    }
    out.push('…');
    out
}
