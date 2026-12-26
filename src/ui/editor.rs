use super::paint::{fit, Look};
use crossterm::event::{Event, KeyCode, KeyModifiers};
use ratatui::{
    layout::{Position, Rect},
    Frame,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Default)]
pub(super) struct Editor {
    pub value: String,
    cursor: usize,
}

impl Editor {
    pub fn new(value: &str) -> Self {
        let mut state = Self::default();
        state.insert(value);
        state
    }

    fn insert(&mut self, text: &str) {
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        self.value.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
    }

    fn left(&self) -> usize {
        self.value[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn right(&self) -> usize {
        self.cursor
            + self.value[self.cursor..]
                .chars()
                .next()
                .map_or(0, char::len_utf8)
    }

    pub fn edit(&mut self, event: Event) {
        if let Event::Paste(s) = event {
            self.insert(&s);
            return;
        }
        let Event::Key(k) = event else {
            return;
        };
        if k.modifiers.contains(KeyModifiers::CONTROL) {
            match k.code {
                KeyCode::Char('a') => self.cursor = 0,
                KeyCode::Char('e') => self.cursor = self.value.len(),
                KeyCode::Char('u') => {
                    self.value.clear();
                    self.cursor = 0;
                }
                _ => {}
            }
            return;
        }
        match k.code {
            KeyCode::Char(c) => self.insert(&c.to_string()),
            KeyCode::Left => self.cursor = self.left(),
            KeyCode::Right => self.cursor = self.right(),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.value.len(),
            KeyCode::Backspace => {
                let start = self.left();
                self.value.drain(start..self.cursor);
                self.cursor = start;
            }
            KeyCode::Delete => {
                let next = self.right();
                self.value.drain(self.cursor..next);
            }
            _ => {}
        }
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, row: u16, look: Look) {
        if row >= area.height || area.width < 3 {
            return;
        }
        let mut start = self.cursor;
        let width = area.width - 2;
        let mut remaining = usize::from(width - 1);
        for (pos, c) in self.value[..self.cursor].char_indices().rev() {
            let w = c.width().unwrap_or_default();
            if w > remaining {
                break;
            }
            remaining -= w;
            start = pos;
        }
        let marker = if start > 0 { "‹ " } else { "> " };
        let text = format!("{}{}", marker, fit(&self.value[start..], width));
        look.text(f, area, row, &text, look.gold());
        let x = self.value[start..self.cursor]
            .width()
            .min(usize::from(width - 1));
        f.set_cursor_position(Position::new(area.x + 2 + x as u16, area.y + row));
    }
}
