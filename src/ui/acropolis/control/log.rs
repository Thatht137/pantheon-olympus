use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui::acropolis) enum Jump {
    Error,
    Warning,
    Previous,
    Next,
}

fn severity(text: &str) -> Option<Jump> {
    let text = text.strip_prefix("! ").unwrap_or(text).trim_start();
    let first = text.split_whitespace().find(|word| {
        let s = word.trim_matches(['[', ']']);
        !s.as_bytes().first().is_some_and(u8::is_ascii_digit)
            || !s
                .chars()
                .all(|c| c.is_ascii_digit() || ":-.,TZ+".contains(c))
    })?;
    let tag = first
        .trim_start_matches('[')
        .split([']', '[', ':', '：'])
        .next()?;
    if !first.starts_with('[')
        && !first.contains([':', '：', '['])
        && tag.chars().any(|c| c.is_ascii_lowercase())
    {
        return None;
    }
    match tag.to_ascii_uppercase().as_str() {
        "ERROR" | "FATAL" | "错误" => Some(Jump::Error),
        "WARN" | "WARNING" | "警告" | "告警" => Some(Jump::Warning),
        _ => None,
    }
}

impl Deck<'_> {
    pub(super) fn current_line(&self) -> Option<usize> {
        let rows = self.display_lines();
        rows.get(self.log_position(rows.len())).map(|(n, _)| *n)
    }

    pub(super) fn mark_log(&mut self) {
        self.hold_log();
        self.view.zone = Zone::Side;
        let Some(n) = self.current_line() else { return };
        let id = self.id().to_owned();
        let marks = self.control.marks.entry(id).or_default();
        if !marks.insert(n) {
            marks.remove(&n);
        }
    }

    pub(super) fn clear_log_filter(&mut self) {
        let line = self.current_line();
        let state = &mut self.view.control;
        state.filter.clear();
        state.context = false;
        if let Some(log) = &state.paused {
            self.view.scroll = log
                .iter()
                .position(|r| Some(r.0) == line)
                .unwrap_or_default();
        }
    }

    pub(super) fn jump_log(&mut self, to: Jump) {
        self.hold_log();
        self.view.zone = Zone::Side;
        let pos = self.current_line();
        let marks = self.control.marks.get(self.id());
        let state = &self.view.control;
        let mut hits = vec![];
        for (index, (n, text)) in state.paused.iter().flatten().enumerate() {
            let matches = match to {
                Jump::Error | Jump::Warning => severity(text) == Some(to),
                _ if !state.filter.is_empty() => text.to_lowercase().contains(&state.filter),
                _ => marks.is_some_and(|v| v.contains(n)),
            };
            if matches {
                hits.push((index, *n));
            }
        }
        let Some(&(index, _)) = (if to == Jump::Previous {
            hits.iter().rev().find(|r| Some(r.1) < pos).or(hits.last())
        } else {
            hits.iter().find(|r| Some(r.1) > pos).or(hits.first())
        }) else {
            self.old.message = self.old.look.t("无匹配", "No match").into();
            return;
        };
        if matches!(to, Jump::Error | Jump::Warning) {
            self.view.control.filter.clear();
        }
        self.view.control.context = true;
        self.view.scroll = index;
    }
}

#[cfg(test)]
#[test]
fn levels_are_explicit() {
    for s in [
        "! [ERROR] range",
        "2026-04-12T13:21:04Z ERROR: range",
        "error[E008]: edge",
        "错误：量程",
    ] {
        assert_eq!(severity(s), Some(Jump::Error));
    }
    for s in ["[warn] range", "WARNING: reading", "[12:53:11] 警告：过载"] {
        assert_eq!(severity(s), Some(Jump::Warning));
    }
    for s in [
        "0 errors",
        "error rate 0.1",
        "! normal",
        "no WARNING",
        "[已遮盖]",
    ] {
        assert_eq!(severity(s), None);
    }
}
