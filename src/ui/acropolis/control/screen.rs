use super::super::layout::{cell, line, part, path};
use super::{status as run_status, *};

pub(in crate::ui::acropolis) fn grid(area: Rect, zone: Zone) -> Grid {
    let mut g = Grid::new(area, zone, true);
    if area.width < 80 || area.height < 22 {
        return g;
    }
    let top = g.main.y - area.y;
    let w = if area.width >= 114 { 20 } else { 15 };
    let h = area.height - top - 1;
    let upper = (h / 2).max(7);
    g.nav = part(area, 0, top, w, h);
    g.main = part(area, w, top, area.width - w, upper);
    g.detail = part(area, w, top + upper, area.width - w, h - upper);
    g.events = Rect::default();
    g
}

fn stamp(row: &Value) -> String {
    row["launched"]
        .as_i64()
        .and_then(|n| chrono::DateTime::from_timestamp(n, 0))
        .map(|v| {
            v.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

fn title(l: Look, n: usize) -> &'static str {
    match n {
        0 => l.t("受管任务", "Tasks"),
        1 => l.t("索引", "Index"),
        _ => l.t("进程", "Processes"),
    }
}

impl Deck<'_> {
    pub(in crate::ui::acropolis) fn monitor_page(&mut self, id: &str) -> Result<()> {
        if self.view.page != Page::Monitor {
            self.switch(View::new(Page::Monitor, vec![]));
        }
        self.view.control.group = 0;
        self.view.zone = Zone::Main;
        self.reset_monitor()?;
        if !id.is_empty() {
            self.view.keep(id);
        }
        Ok(())
    }
    pub(super) fn reset_monitor(&mut self) -> Result<()> {
        self.view.query.clear();
        self.view.rows.clear();
        self.view.pos = 0;
        self.view.scroll = 0;
        self.view.control.filter.clear();
        self.view.control.paused = None;
        self.load_monitor()
    }
    fn monitor_rows(&mut self, mut rows: Vec<Value>) {
        let id = self.id().to_owned();
        let q = self.view.query.to_lowercase();
        if !q.is_empty() {
            rows.retain(|r| {
                let s = format!(
                    "{} {} {} {}",
                    field(r, "title"),
                    field(r, "project_name"),
                    field(r, "state"),
                    field(r, "summary")
                )
                .to_lowercase();
                q.split_whitespace().all(|w| s.contains(w))
            });
        }
        self.view.rows = rows;
        self.view.keep(&id);
        if self.id() != id {
            self.view.control.paused = None;
            self.view.control.filter.clear();
            self.view.scroll = 0;
        }
    }
    pub(super) fn load_processes(&mut self, reorder: bool) {
        use std::collections::HashMap;
        let mut rows = array(&self.pulse.latest.sample, "rows").to_vec();
        let sort = self.view.control.sort;
        for r in &mut rows {
            r["id"] = json!(format!(
                "proc:{}/{}/{}",
                r["pid"],
                r["started"],
                field(r, "title")
            ));
        }
        if reorder || self.view.rows.is_empty() {
            match sort {
                1 => rows.sort_by_key(|r| std::cmp::Reverse(r["memory_bytes"].as_u64())),
                2 => rows.sort_by_key(|r| r["pid"].as_u64()),
                _ => {}
            }
        } else {
            let order: HashMap<_, _> = self
                .view
                .rows
                .iter()
                .enumerate()
                .map(|(k, r)| (field(r, "id"), k))
                .collect();
            rows.sort_by_key(|r| order.get(field(r, "id")).copied().unwrap_or(usize::MAX));
        }
        self.monitor_rows(rows);
    }
    fn indexing(&self) -> Vec<Value> {
        let mut out = vec![];
        let l = self.old.look;
        if let Some(job) = &self.old.job {
            out.push(
                json!({"id":"index","title":l.t("档案操作","Workspace"),"summary":job.label(l)}),
            )
        }
        if self
            .old
            .watch
            .as_ref()
            .is_some_and(|w| w.scanning.load(Ordering::Relaxed))
        {
            out.push(json!({"id":"inventory","title":l.t("目录清点","Inventory"),"summary":l.t("索引中","Indexing")}));
        }
        if let Some(w) = self
            .observer
            .as_ref()
            .filter(|w| w.scanning.load(Ordering::Relaxed))
        {
            out.push(json!({"id":"research","title":l.t("科研目录","Research sources"),"summary":format!("{}   {}",l.t("已处理","Processed"),w.processed.load(Ordering::Relaxed))}));
        }
        if self.git_job.is_some() {
            out.push(
                json!({"id":"git","title":"Git","summary":l.t("读取快照","Reading snapshot")}),
            );
        }
        out
    }
    pub(in crate::ui::acropolis) fn load_monitor(&mut self) -> Result<()> {
        match self.view.control.group {
            0 => {
                let mut entries = self.control.recent.clone();
                for r in self.control.runner.runs.iter().rev() {
                    let info = r.info();
                    if let Some(row) = entries.iter_mut().find(|v| v["id"] == r.id) {
                        for (key, value) in info.as_object().unwrap() {
                            row[key] = value.clone();
                        }
                    } else if r.live() {
                        entries.insert(0, info);
                    }
                }
                self.monitor_rows(entries);
            }
            1 => self.monitor_rows(self.indexing()),
            _ => self.load_processes(false),
        }
        Ok(())
    }
    pub(in crate::ui::acropolis) fn monitor_tick(&mut self) -> Result<()> {
        if self.view.control.group > 0 {
            self.load_monitor()?;
        }
        Ok(())
    }
    pub(super) fn hold_log(&mut self) {
        if self.view.control.paused.is_some() {
            return;
        }
        let logs = self.control.logs(self.id());
        let id = self.id().to_owned();
        if let Some(marks) = self.control.marks.get_mut(&id) {
            marks.retain(|n| logs.first().is_some_and(|r| *n >= r.0))
        }
        self.view.scroll = logs.len().saturating_sub(1);
        self.view.control.end = logs.last().map_or(0, |r| r.0);
        self.view.control.paused = Some(logs);
    }
    pub(super) fn display_lines(&self) -> Vec<(usize, String)> {
        let state = &self.view.control;
        let mut lines = state
            .paused
            .clone()
            .unwrap_or_else(|| self.control.logs(self.id()));
        if !state.context && !state.filter.is_empty() {
            lines.retain(|(_, s)| s.to_lowercase().contains(&state.filter));
        }
        lines
    }
    pub(super) fn log_position(&self, count: usize) -> usize {
        let last = count.saturating_sub(1);
        if self.view.control.paused.is_some() {
            self.view.scroll.min(last)
        } else {
            last
        }
    }
    pub(in crate::ui::acropolis) fn monitor_select(&mut self, z: Zone, index: usize) -> Result<()> {
        match z {
            Zone::Nav => {
                if self.view.control.group != index {
                    self.view.control.group = index;
                    self.reset_monitor()?;
                }
            }
            Zone::Main => {
                if self.view.pos != index {
                    self.view.pos = index;
                    self.view.control.filter.clear();
                    self.view.control.paused = None;
                    self.view.scroll = 0;
                }
            }
            Zone::Side => {
                if self.view.control.group == 0 {
                    self.hold_log();
                }
                self.view.scroll = index;
            }
            _ => {}
        }
        Ok(())
    }
    pub(in crate::ui::acropolis) fn monitor_step(&mut self, z: Zone, by: isize) -> Result<()> {
        let (old, n) = match z {
            Zone::Nav => (self.view.control.group, 3),
            Zone::Main => (self.view.pos, self.view.rows.len()),
            _ if self.view.control.group == 0 => {
                self.hold_log();
                (self.view.scroll, self.display_lines().len())
            }
            _ => (self.view.scroll, usize::MAX),
        };
        self.monitor_select(z, old.saturating_add_signed(by).min(n.saturating_sub(1)))
    }
    pub(in crate::ui::acropolis) fn monitor_enter(&mut self) -> Result<()> {
        match self.view.zone {
            Zone::Nav => self.view.zone = Zone::Main,
            Zone::Side if self.view.control.group == 0 => self.manage(Op::Inspect)?,
            _ => self.view.zone = Zone::Side,
        }
        Ok(())
    }
    pub(in crate::ui::acropolis) fn monitor_menu(&self) -> Vec<(String, Action)> {
        let state = &self.view.control;
        let l = self.old.look;
        let mut items = vec![];
        let run = self.control.runner.get(self.id());
        if let Some(r) = run {
            items.push(item(
                if state.paused.is_some() {
                    l.t("恢复跟随", "Follow")
                } else {
                    l.t("暂停跟随", "Pause")
                },
                Op::Follow,
            ));
            items.push(item(l.t("查找日志", "Search log"), Op::Find));
            items.push(item(l.t("复制选中行", "Copy line"), Op::Copy));
            if r.may_force() {
                items.push(item(l.t("强制结束", "Force stop"), Op::Stop));
            } else if r.live() && r.state == "running" {
                items.push(item(l.t("停止任务", "Stop task"), Op::Stop));
            }
        }
        if run.is_some() && state.paused.is_some() {
            for (text, op) in [
                (l.t("下一错误", "Next error"), Op::Jump(Jump::Error)),
                (l.t("下一警告", "Next warning"), Op::Jump(Jump::Warning)),
                (l.t("书签", "Bookmark"), Op::Mark),
                (l.t("上一处", "Previous"), Op::Jump(Jump::Previous)),
                (l.t("下一处", "Next"), Op::Jump(Jump::Next)),
            ] {
                items.push(item(text, op));
            }
        }
        if self.control.quit {
            items.push(item(l.t("保留窗口", "Stay"), Op::CancelExit));
        }
        if state.group == 2 {
            items.push(item(l.t("重排进程", "Rank processes"), Op::Reorder));
        }
        for k in 0..3 {
            items.push(item(title(l, k), Op::Group(k)));
        }
        items
    }
    pub(in crate::ui::acropolis) fn monitor_key(&mut self, k: Key) -> Result<bool> {
        if self.view.page != Page::Monitor {
            return Ok(false);
        }
        let log = self.control.runner.get(self.id()).is_some();
        match k {
            Key::Char('/') if log && self.view.zone == Zone::Side => self.manage(Op::Find)?,
            Key::Char(' ') if log => self.manage(Op::Follow)?,
            Key::Char('y') if log => self.manage(Op::Copy)?,
            Key::Char('b') if log && self.view.zone == Zone::Side => self.manage(Op::Mark)?,
            Key::Char(c @ ('e' | 'w' | '[' | ']')) if log && self.view.zone == Zone::Side => {
                let to = match c {
                    'e' => Jump::Error,
                    'w' => Jump::Warning,
                    '[' => Jump::Previous,
                    _ => Jump::Next,
                };
                self.manage(Op::Jump(to))?;
            }
            Key::Esc if !self.view.control.filter.is_empty() => self.clear_log_filter(),
            Key::Char('z') if self.view.control.group == 2 => self.manage(Op::Reorder)?,
            Key::Char(
                'o' | 'O' | 'f' | 'p' | 'm' | 'e' | 't' | 'a' | 'l' | 'c' | 'v' | 'u' | 'i' | 'I',
            )
            | Key::F(2) => {
                self.old.message = self
                    .old
                    .look
                    .t("监控仅显示状态", "Read-only snapshot")
                    .into()
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(in crate::ui::acropolis) fn monitor_screen(&mut self, f: &mut Frame) {
        let l = self.old.look;
        let g = grid(f.area(), self.view.zone);
        self.resources(f, g);
        let group = self.view.control.group;
        if !g.nav.is_empty() {
            let r = l.box_in(
                f,
                g.nav,
                l.t("1 监控", "1 Monitor"),
                self.view.zone == Zone::Nav,
            );
            let counts = [
                self.control.runner.busy(),
                self.indexing().len(),
                array(&self.pulse.latest.sample, "rows").len(),
            ];
            for (i, n) in counts.iter().enumerate() {
                let label = title(l, i);
                let style = if group == i { l.selected() } else { l.panel() };
                let y = i as u16;
                line(f, r, y, style);
                cell(f, r, 0, y, r.width, &format!(" {label}  {n}"), style);
                self.hit(part(r, 0, y, r.width, 1), Hit::Select(Zone::Nav, i));
            }
            cell(f, r, 1, 5, r.width, "2 s / 60 s", l.ice());
            let t = field(&self.pulse.latest.sample, "updated_at");
            let time = chrono::DateTime::parse_from_rfc3339(t)
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format("%H:%M:%S")
                        .to_string()
                })
                .unwrap_or_else(|_| "—".into());
            cell(f, r, 1, 6, r.width, &time, l.soft());
            if let Some(v) = self.pulse.latest.metrics.vram {
                cell(f, r, 1, 8, r.width, &format!("VRAM {v:.0}%"), l.ice());
            }
        }
        if !g.main.is_empty() {
            let suffix = if group == 2 {
                ["CPU", "RAM", "PID"][self.view.control.sort]
            } else {
                ""
            };
            let heading = format!("2 {}    {suffix}", title(l, group));
            let r = l.box_in(f, g.main, &heading, self.view.zone == Zone::Main);
            if self.view.rows.is_empty() {
                let empty = if !self.view.query.is_empty() {
                    l.t("没有匹配项", "No match")
                } else {
                    match group {
                        0 => l.t("暂无运行记录", "No task runs"),
                        1 => l.t("当前空闲", "Idle"),
                        _ => l.t("暂无采样", "No sample"),
                    }
                };
                cell(f, r, 1, 0, r.width, empty, l.soft());
            }
            let first = offset(self.view.pos, self.view.rows.len(), r.height as usize);
            for (y, i) in (first..self.view.rows.len())
                .take(r.height as usize)
                .enumerate()
            {
                let row = &self.view.rows[i];
                let y = y as u16;
                let style = if self.view.pos == i {
                    l.selected()
                } else {
                    l.panel()
                };
                line(f, r, y, style);
                let w = (r.width / 3).clamp(13, 34);
                let label = field(row, "title");
                if group == 0 {
                    cell(f, r, 0, y, 12, run_status(l, field(row, "state")), style);
                    cell(f, r, 12, y, w, label, style);
                    cell(f, r, w + 13, y, w, field(row, "project_name"), style);
                    if r.width > 2 * w + 30 {
                        cell(f, r, 2 * w + 14, y, 16, &stamp(row), style);
                    }
                } else {
                    cell(f, r, 1, y, w, label, style);
                    cell(f, r, w + 2, y, r.width, field(row, "summary"), style);
                }
                self.hit(part(r, 0, y, r.width, 1), Hit::Select(Zone::Main, i));
            }
        }
        if !g.detail.is_empty() {
            if group == 0 {
                self.run_details(f, g.detail);
            } else {
                let name = if group == 2 {
                    l.t("3 进程   只读", "3 Process   read only")
                } else {
                    l.t("3 进度", "3 Progress")
                };
                let r = l.box_in(f, g.detail, name, self.view.zone == Zone::Side);
                let current = self.current();
                let mut lines = vec![field(current, "title").to_owned()];
                if group == 2 {
                    lines.extend(
                        array(current, "detail")
                            .iter()
                            .filter_map(|s| s.as_str().map(str::to_string)),
                    );
                    lines.push(field(&self.pulse.latest.sample, "updated_at").into());
                    lines.push(field(&self.pulse.latest.sample, "source").into());
                } else {
                    lines.push(field(current, "summary").into())
                }
                self.lines(f, r, &lines);
                self.hit(r, Hit::Select(Zone::Side, 0));
            }
        }
    }
    fn run_details(&mut self, f: &mut Frame, area: Rect) {
        let l = self.old.look;
        let key = self.id();
        let state = &self.view.control;
        let suffix = if state.paused.is_some() {
            let added = self.control.total(key).saturating_sub(state.end);
            format!(
                "    {}  +{added}    {}",
                l.t("已暂停", "Paused"),
                state.filter
            )
        } else {
            String::new()
        };
        let r = l.box_in(
            f,
            area,
            &format!("3 {}{suffix}", l.t("日志", "Log")),
            self.view.zone == Zone::Side,
        );
        let row = self.current();
        if row.is_null() {
            return;
        }
        let code = row["code"]
            .as_i64()
            .map(|v| format!("    exit {v}"))
            .unwrap_or_default();
        let header = format!(
            "{}    {}    {}{code}",
            stamp(row),
            field(row, "title"),
            run_status(l, field(row, "state"))
        );
        cell(f, r, 0, 0, r.width, &header, l.ice());
        cell(
            f,
            r,
            0,
            1,
            r.width,
            &path(field(row, "path"), r.width),
            l.soft(),
        );
        let buttons = self.monitor_menu();
        let mut x = 0;
        for (text, action) in buttons {
            if matches!(action, Action::Manage(Op::Group(_))) {
                continue;
            }
            let w = unicode_width::UnicodeWidthStr::width(text.as_str()) as u16 + 2;
            if x + w > r.width {
                break;
            }
            cell(f, r, x, 2, w, &format!(" {text} "), l.gold());
            self.hit(part(r, x, 2, w, 1), Hit::Act(action));
            x += w + 1;
        }
        let lines = self.display_lines();
        let pos = self.log_position(lines.len());
        let max = r.height.saturating_sub(3) as usize;
        if lines.is_empty() {
            let text = if !self.view.control.filter.is_empty() {
                l.t("无匹配", "No match")
            } else if self.control.runner.get(self.id()).is_none() {
                l.t("仅保留运行记录", "Run metadata only")
            } else {
                l.t("暂无输出", "No output")
            };
            cell(f, r, 0, 3, r.width, text, l.soft());
        }
        let start = offset(pos, lines.len(), max);
        for (i, (n, s)) in lines.iter().enumerate().skip(start).take(max) {
            let y = (i - start) as u16 + 3;
            let style = if self.view.zone == Zone::Side && pos == i {
                l.selected()
            } else {
                l.panel()
            };
            line(f, r, y, style);
            let marked = self
                .control
                .marks
                .get(self.id())
                .is_some_and(|set| set.contains(n));
            let number = if marked {
                format!("▸{n}")
            } else {
                n.to_string()
            };
            cell(
                f,
                r,
                0,
                y,
                7,
                &number,
                if marked { l.gold() } else { l.soft() },
            );
            cell(f, r, 8, y, r.width, s, style);
            self.hit(part(r, 0, y, r.width, 1), Hit::Select(Zone::Side, i));
        }
    }
}
