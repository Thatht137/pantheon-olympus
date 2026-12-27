use super::{layout::*, *};

pub(super) const BUTTONS: usize = 8;

#[derive(Default)]
pub(super) struct Groups {
    pub(super) closed: [bool; 5],
    pub(super) counts: [usize; 5],
}

pub(super) fn name(l: Look, k: usize) -> &'static str {
    l.t(
        ["置顶", "进行中", "暂停", "完成", "归档"][k],
        ["Pinned", "Active", "Paused", "Done", "Archive"][k],
    )
}
fn bucket(p: &Value) -> usize {
    if p["pinned"] == 1 {
        0
    } else {
        match field(p, "status") {
            "paused" => 2,
            "completed" => 3,
            "archived" => 4,
            _ => 1,
        }
    }
}

impl View {
    pub(super) fn filter_projects(&mut self) {
        self.groups.counts = [0; 5];
        self.rows.sort_by_key(bucket);
        self.rows.retain(|p| {
            let k = bucket(p);
            self.groups.counts[k] += 1;
            !self.groups.closed[k]
        });
    }
}

impl Deck<'_> {
    pub(super) fn load_docs(&mut self, resume: bool) -> Result<()> {
        let last = if resume {
            None
        } else {
            self.doc().map(|r| field(r, "path").to_owned())
        };
        let path = last
            .as_deref()
            .unwrap_or_else(|| field(self.current(), "anchor"))
            .to_owned();
        self.view.docs = ws::docs(self.old.db, self.id(), &path)?;
        self.view.detail = catalog::neighbors(self.old.db, self.id())?;
        if resume || last.is_some() {
            if let Some(i) = self.view.docs.iter().position(|d| d["path"] == path) {
                self.view.side = BUTTONS + i
            } else if resume || self.view.docs.is_empty() {
                self.view.side = 0;
            } else {
                self.view.side = self.view.side.min(BUTTONS + self.view.docs.len() - 1);
            }
        }
        Ok(())
    }
    pub(super) fn doc(&self) -> Option<&Value> {
        if self.view.page == Page::Projects {
            return self.view.docs.get(self.view.side.checked_sub(BUTTONS)?);
        }
        None
    }
    pub(super) fn project(&mut self, f: &mut Frame, g: Grid) {
        let l = self.old.look;
        if !g.nav.is_empty() {
            let r = l.box_in(
                f,
                g.nav,
                l.t("1 项目", "1 Projects"),
                self.view.zone == Zone::Nav,
            );
            let mut start = 0;
            let mut active = 0;
            let mut bands = vec![];
            for (k, &count) in self.view.groups.counts.iter().enumerate() {
                if count == 0 {
                    continue;
                }
                bands.push((None, k));
                if self.view.groups.closed[k] {
                    continue;
                }
                for index in start..start + count {
                    if index == self.view.pos {
                        active = bands.len();
                    }
                    bands.push((Some(index), k));
                }
                start += count;
            }
            let top = offset(active, bands.len(), r.height as usize);
            for (y, (entry, k)) in bands
                .into_iter()
                .skip(top)
                .take(r.height as usize)
                .enumerate()
            {
                let y = y as u16;
                let area = part(r, 0, y, r.width, 1);
                if let Some(i) = entry {
                    let p = &self.view.rows[i];
                    let style = if i == self.view.pos {
                        l.selected()
                    } else if k == 4 {
                        l.soft()
                    } else {
                        l.panel()
                    };
                    line(f, r, y, style);
                    cell(f, r, 2, y, r.width, field(p, "title"), style);
                    self.hit(area, Hit::Select(Zone::Nav, i));
                } else {
                    let glyph = if self.view.groups.closed[k] {
                        "▸"
                    } else {
                        "▾"
                    };
                    let text = format!("{glyph} {}  {}", name(l, k), self.view.groups.counts[k]);
                    cell(f, r, 0, y, r.width, &text, l.ice());
                    self.hit(area, Hit::Act(Action::Fold(k)));
                }
            }
        }
        if !g.main.is_empty() {
            let row = self.current();
            let title = field(row, "title").to_owned();
            let r = l.box_in(
                f,
                g.main,
                &format!("2  {title}"),
                self.view.zone == Zone::Main,
            );
            if row.is_null() {
                if self.view.groups.counts.iter().any(|&n| n > 0) {
                    cell(
                        f,
                        r,
                        1,
                        1,
                        r.width,
                        l.t("展开项目", "Expand projects"),
                        l.gold(),
                    );
                    self.hit(r, Hit::Act(Action::Fold(5)));
                    return;
                }
                cell(
                    f,
                    r,
                    1,
                    1,
                    r.width,
                    l.t("登记第一个项目", "Register a project"),
                    l.gold(),
                );
                self.hit(r, Hit::Act(Action::Register));
                return;
            }
            let folder = field(row, "path");
            cell(f, r, 0, 0, r.width, &path(folder, r.width), l.soft());
            let state = status(l, field(row, "status"));
            let goal = if field(row, "goal").is_empty() {
                field(row, "summary")
            } else {
                field(row, "goal")
            };
            cell(f, r, 0, 1, r.width, &format!("{state}   {goal}"), l.panel());
            let step = field(row, "next_step");
            if !step.is_empty() {
                cell(f, r, 0, 2, r.width, &format!("NEXT   {step}"), l.ice());
            }
            let top = if r.height >= 9 { 4 } else { 2 };
            let actions = [
                l.t("继续工作", "Continue"),
                l.t("在编辑器打开", "Open editor"),
                l.t("终端", "Terminal"),
                l.t("打开目录", "Open folder"),
                l.t("查看文件", "Files"),
                l.t("本机任务", "Tasks"),
                l.t("记录停点", "Next step"),
                l.t("项目设置", "Project actions"),
            ];
            let count = BUTTONS + self.view.docs.len();
            let limit = r.height.saturating_sub(top) as usize;
            let start = offset(self.view.side, count, limit);
            for (y, index) in (start..count).take(limit).enumerate() {
                let y = y as u16 + top;
                let active = index == self.view.side;
                let style = if active {
                    l.selected()
                } else if index < BUTTONS {
                    l.ice()
                } else {
                    l.panel()
                };
                let (icon, text) = if index < BUTTONS {
                    (
                        [
                            icons::COMPASS,
                            icons::SCROLL,
                            icons::LAPTOP,
                            icons::FOLDER,
                            icons::DIVIDERS,
                            icons::MONITOR,
                            icons::NOTE,
                            icons::GEAR,
                        ][index],
                        actions[index],
                    )
                } else {
                    let file = &self.view.docs[index - BUTTONS];
                    (
                        icons::PAGE,
                        file["short_path"]
                            .as_str()
                            .unwrap_or_else(|| field(file, "title")),
                    )
                };
                if active {
                    line(f, r, y, style)
                }
                let label = path(text, r.width.saturating_sub(5));
                cell(f, r, 1, y, r.width, &format!("{icon}  {label}"), style);
                self.hit(part(r, 0, y, r.width, 1), Hit::Select(Zone::Main, index));
            }
        }
        if !g.detail.is_empty() {
            let side = l.box_in(
                f,
                g.detail,
                l.t("3 工作现场", "3 Context"),
                self.view.zone == Zone::Side,
            );
            let row = self.current();
            let repo = self.repository(field(row, "id"));
            let mut lines = Vec::new();
            if let Some(file) = self.doc() {
                lines.push(field(file, "title").to_owned());
                lines.push(field(file, "path").to_owned());
                lines.push(String::new());
            }
            if !field(row, "anchor").is_empty()
                && !self.doc().is_some_and(|d| d["path"] == row["anchor"])
            {
                lines.push(field(row, "anchor").into());
            }
            if !field(row, "next_step").is_empty() && g.main.is_empty() {
                lines.push(field(row, "next_step").into());
            }
            let task = self.control.state(self.id(), l);
            if !task.is_empty() {
                lines.push(task);
                if let Some(run) = self.control.runner.project(self.id()) {
                    let tail = run
                        .tail
                        .lines()
                        .rev()
                        .take(3)
                        .map(|s| s.1.clone())
                        .collect::<Vec<_>>();
                    lines.extend(tail.into_iter().rev());
                }
                lines.push(String::new());
            }
            if !repo.is_null() {
                lines.push(String::new());
                if repo["cached"] == true {
                    lines.push(format!(
                        "{}  {}",
                        l.t("上次读取", "Last read"),
                        field(repo, "sampled")
                    ));
                }
                lines.extend(
                    array(repo, "detail")
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned)),
                );
            } else if !field(row, "path").is_empty() {
                lines.push(l.t("本地目录", "Local folder").into());
            }
            if let Some(links) = self.view.detail.as_array().filter(|v| !v.is_empty()) {
                lines.push(String::new());
                for link in links.iter().take(6) {
                    let dir = if link["direction"] == "out" {
                        "→"
                    } else {
                        "←"
                    };
                    lines.push(format!(
                        "{dir} {}    {}",
                        field(link, "relation"),
                        field(link, "title")
                    ));
                }
            }
            if row["touched"].is_number() {
                lines.push(format!(
                    "{}    {}",
                    l.t("最近工作", "Last work"),
                    elapsed(&row["touched"], l)
                ));
            }
            for e in self
                .events
                .iter()
                .filter(|e| {
                    e["id"] == row["id"]
                        && field(e, "anchor") != field(row, "anchor")
                        && e["source"] == "OPEN"
                })
                .take(3)
            {
                let file = std::path::Path::new(field(e, "anchor"));
                if let Some(value) = file.file_name() {
                    lines.push(value.to_string_lossy().into_owned());
                }
            }
            self.lines(f, side, &lines);
            self.hit(side, Hit::Select(Zone::Side, 0));
        }
    }

    pub(super) fn lines(&mut self, f: &mut Frame, r: Rect, lines: &[String]) {
        self.view.scroll = self.text_rows(f, r, lines, self.view.scroll);
    }

    fn text_rows(&self, f: &mut Frame, r: Rect, lines: &[String], scroll: usize) -> usize {
        if r.is_empty() {
            return scroll;
        }
        let l = self.old.look;
        let lines = lines
            .iter()
            .flat_map(|s| wrap(s, r.width))
            .collect::<Vec<_>>();
        let top = scroll.min(lines.len().saturating_sub(r.height as usize));
        for (i, text) in lines.iter().skip(top).take(r.height as usize).enumerate() {
            cell(
                f,
                r,
                0,
                i as u16,
                r.width,
                text,
                if i == 0 { l.gold() } else { l.panel() },
            )
        }
        top
    }

    fn file_sections(&self, row: &Value) -> (Vec<String>, Vec<String>) {
        let l = self.old.look;
        let path = field(row, "path");
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_else(|| field(row, "title"));
        let body = vec![
            name.to_owned(),
            String::new(),
            archive::preview(l, row).to_owned(),
        ];
        let mut sources: Vec<String> = Vec::new();
        for key in ["owner", "next_step", "summary", "locator", "evidence_hit"] {
            let text = field(row, key);
            if !text.is_empty() && text != name && !sources.iter().any(|s| s == text) {
                sources.push(text.to_owned());
            }
        }
        if !sources.is_empty() {
            sources.push(String::new());
        }
        sources.push(path.to_owned());
        for file in array(row, "files") {
            let other = field(file, "path");
            if !other.is_empty() && other != path {
                sources.push(other.to_owned());
            }
        }
        for link in array(row, "links") {
            let label = field(link, "title");
            if !label.is_empty() && label != field(row, "owner") {
                sources.push(label.to_owned());
            }
        }
        (body, sources)
    }

    pub(super) fn record_lines(&self, r: &Value) -> Vec<String> {
        let l = self.old.look;
        let mut out = vec![field(r, "title").to_owned()];
        for key in [
            "owner",
            "next_step",
            "reason",
            "summary",
            "snippet",
            "evidence_hit",
            "anchor",
            "path",
            "locator",
        ] {
            if !field(r, key).is_empty() && field(r, key) != field(r, "title") {
                out.push(field(r, key).into());
            }
        }
        for e in array(r, "evidence") {
            let state = if e["conflict"] == 1 {
                l.t("冲突", "Conflict")
            } else {
                label(l, field(e, "review_state"))
            };
            out.push(format!(
                "{}  {}  {state}",
                match field(e, "field") {
                    "missing_equipment" => l.t("所缺设备", "Required equipment"),
                    k =>
                        if l.en {
                            k
                        } else {
                            crate::materials::label(k)
                        },
                },
                field(e, "value")
            ));
            if !field(e, "locator").is_empty() {
                out.push(field(e, "locator").into());
            }
        }
        for what in ["paths", "files", "samples"] {
            for item in array(r, what) {
                let name = field(item, if what == "samples" { "title" } else { "path" });
                if !name.is_empty() && name != field(r, "path") {
                    out.push(name.into());
                }
            }
        }
        out
    }

    pub(super) fn results(&mut self, f: &mut Frame, g: Grid) {
        let l = self.old.look;
        self.navigation(f, g.nav);
        let detail = self.view.page == Page::Detail;
        let row = self.current();
        let (body, sources) = (detail && row["kind"] == "file" && !field(row, "path").is_empty())
            .then(|| self.file_sections(row))
            .unzip();
        let label = if self.view.files_only {
            l.t("文件", "Files")
        } else {
            self.view.page.name(l)
        };
        if !g.main.is_empty() {
            let title = if detail {
                format!("2  {label}")
            } else {
                format!(
                    "2  {label}  {}/{}   {}",
                    (self.view.pos + 1).min(self.view.rows.len()),
                    self.view.rows.len(),
                    self.view.query
                )
            };
            let r = l.box_in(f, g.main, &title, self.view.zone == Zone::Main);
            if detail {
                let content = body.unwrap_or_else(|| self.record_lines(self.current()));
                self.view.body_scroll = self.text_rows(f, r, &content, self.view.body_scroll);
            } else {
                let total = self.view.rows.len();
                if total == 0 {
                    cell(
                        f,
                        r,
                        1,
                        0,
                        r.width,
                        l.t("没有匹配记录", "No matches"),
                        l.soft(),
                    );
                    for (i, (label, act)) in self.empty_search().into_iter().enumerate() {
                        let y = i as u16 + 2;
                        let style = if self.view.pos == i {
                            l.selected()
                        } else {
                            l.panel()
                        };
                        line(f, r, y, style);
                        cell(f, r, 1, y, r.width, label, style);
                        self.hit(part(r, 0, y, r.width, 1), Hit::Act(act));
                    }
                }
                let n = usize::from(r.height) / 2;
                let start = offset(self.view.pos, total, n);
                for (index, i) in (start..total).take(n).enumerate() {
                    let row = &self.view.rows[i];
                    let y = index as u16 * 2;
                    let on = i == self.view.pos;
                    let style = if on { l.selected() } else { l.panel() };
                    if on {
                        line(f, r, y, style)
                    }
                    let (kind, year) = if row["case"] == 1 {
                        (l.t("材料", "Material"), field(row, "source_year"))
                    } else {
                        (
                            super::super::view::label(l, field(row, "kind")),
                            field(row, "event_year"),
                        )
                    };
                    let title = [kind, year, field(row, "title")]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("  ");
                    cell(f, r, 0, y, r.width, &title, style);
                    let hint = ["evidence_hit", "snippet", "path", "summary"]
                        .into_iter()
                        .map(|k| field(row, k))
                        .find(|s| !s.is_empty())
                        .unwrap_or("");
                    cell(
                        f,
                        r,
                        2,
                        y + 1,
                        r.width,
                        &format!(
                            "{}   {}",
                            field(row, "reason"),
                            hint.split_whitespace().collect::<Vec<_>>().join(" ")
                        ),
                        l.soft(),
                    );
                    self.hit(part(r, 0, y, r.width, 2), Hit::Select(Zone::Main, i));
                }
            }
        }
        if !g.detail.is_empty() {
            let r = l.box_in(
                f,
                g.detail,
                l.t("3 来源", "3 Source"),
                self.view.zone == Zone::Side,
            );
            let value = if self.view.detail.is_null() {
                self.current()
            } else {
                &self.view.detail
            };
            let lines = if let Some(sources) = sources {
                sources
            } else if detail {
                let mut labels = vec![];
                for key in ["title", "anchor"] {
                    let text = field(&value["note_source"], key);
                    if !text.is_empty() {
                        labels.push(text.to_owned());
                    }
                }
                for item in array(value, "neighbors") {
                    labels.push(format!(
                        "{}  {}",
                        field(item, "relation"),
                        field(item, "title")
                    ));
                }
                for event in array(value, "events") {
                    labels.push(format!(
                        "{}  {}",
                        field(event, "date_value"),
                        super::super::view::label(l, field(event, "kind"))
                    ));
                }
                labels
            } else {
                let mut lines = self.record_lines(value);
                if value["kind"] == "award" && self.current()["case"] != 1 {
                    let summary = std::iter::once(field(self.current(), "event_year"))
                        .chain(array(value, "aliases").iter().filter_map(Value::as_str))
                        .filter(|v| !v.is_empty())
                        .take(4)
                        .collect::<Vec<_>>()
                        .join("  ");
                    if !summary.is_empty() {
                        lines.insert(1, summary);
                    }
                }
                lines
            };
            self.lines(f, r, &lines);
            if !self.view.rows.is_empty() {
                self.hit(r, Hit::Select(Zone::Side, 0));
            }
        }
    }
}
