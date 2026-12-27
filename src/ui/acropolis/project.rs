use super::{layout::*, *};

pub(super) const BUTTONS: usize = 5;

impl Deck<'_> {
    pub(super) fn load_docs(&mut self) -> Result<()> {
        let last = self.doc().map(|r| field(r, "path").to_owned());
        self.view.docs = ws::docs(self.old.db, self.id())?;
        let path = last
            .as_deref()
            .unwrap_or_else(|| field(self.current(), "anchor"));
        if let Some(i) = self.view.docs.iter().position(|d| d["path"] == path) {
            self.view.side = BUTTONS + i
        } else {
            self.view.side = self.view.side.min(BUTTONS - 1)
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
            let start = offset(self.view.pos, self.view.rows.len(), r.height as usize);
            for (y, index) in (start..self.view.rows.len())
                .take(r.height as usize)
                .enumerate()
            {
                let p = &self.view.rows[index];
                let style = if index == self.view.pos {
                    l.selected()
                } else if p["status"] == "archived" {
                    l.soft()
                } else {
                    l.panel()
                };
                let marker = if p["pinned"] == 1 {
                    "★"
                } else if p["status"] == "paused" {
                    "Ⅱ"
                } else if p["status"] == "archived" {
                    "□"
                } else {
                    " "
                };
                line(f, r, y as u16, style);
                cell(
                    f,
                    r,
                    0,
                    y as u16,
                    r.width,
                    &format!("{marker} {}", field(p, "title")),
                    style,
                );
                self.hit(
                    part(r, 0, y as u16, r.width, 1),
                    Hit::Select(Zone::Nav, index),
                );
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
                l.t("打开目录", "Open folder"),
                l.t("查看文件", "Files"),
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
                            icons::FOLDER,
                            icons::DIVIDERS,
                            icons::NOTE,
                            icons::GEAR,
                        ][index],
                        actions[index],
                    )
                } else {
                    let file = &self.view.docs[index - BUTTONS];
                    (icons::PAGE, field(file, "title"))
                };
                if active {
                    line(f, r, y, style)
                }
                cell(f, r, 1, y, r.width, &format!("{icon}  {text}"), style);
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
            if !repo.is_null() {
                lines.push(String::new());
                lines.extend(
                    array(repo, "detail")
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned)),
                );
            } else if !field(row, "path").is_empty() {
                lines.push(l.t("本地目录", "Local folder").into());
            }
            for e in self.events.iter().filter(|e| e["id"] == row["id"]).take(4) {
                lines.push(format!("{}  {}", field(e, "source"), field(e, "title")));
            }
            self.lines(f, side, &lines);
            self.hit(side, Hit::Select(Zone::Side, 0));
        }
    }

    pub(super) fn lines(&self, f: &mut Frame, r: Rect, lines: &[String]) {
        if r.is_empty() {
            return;
        }
        let l = self.old.look;
        let lines = lines
            .iter()
            .flat_map(|s| wrap(s, r.width))
            .collect::<Vec<_>>();
        let top = self
            .view
            .scroll
            .min(lines.len().saturating_sub(r.height as usize));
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
    }

    pub(super) fn record_lines(&self, r: &Value) -> Vec<String> {
        let l = self.old.look;
        let mut out = vec![field(r, "title").to_owned()];
        for key in [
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
                out.push(field(item, if what == "samples" { "title" } else { "path" }).into());
            }
        }
        out
    }

    pub(super) fn results(&mut self, f: &mut Frame, g: Grid) {
        let l = self.old.look;
        self.navigation(f, g.nav);
        let detail = self.view.page == Page::Detail;
        let label = if self.view.files_only {
            l.t("文件", "Files")
        } else {
            self.view.page.name(l)
        };
        if !g.main.is_empty() {
            let title = format!("2  {label}  {}", self.view.query);
            let r = l.box_in(f, g.main, &title, self.view.zone == Zone::Main);
            if detail {
                self.lines(f, r, &self.record_lines(self.current()));
            } else {
                let total = self.view.rows.len();
                if total == 0 {
                    cell(
                        f,
                        r,
                        1,
                        1,
                        r.width,
                        l.t("没有匹配记录", "No matches"),
                        l.soft(),
                    );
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
                    let title = format!(
                        "{}  {}",
                        super::super::view::label(l, field(row, "kind")),
                        field(row, "title")
                    );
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
            let lines = if detail {
                let mut labels = vec![];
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
                        field(event, "kind")
                    ));
                }
                labels
            } else {
                self.record_lines(value)
            };
            self.lines(f, r, &lines);
            self.hit(r, Hit::Select(Zone::Side, 0));
        }
    }
}
