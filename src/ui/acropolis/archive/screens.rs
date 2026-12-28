use super::*;
use Op::*;

fn value<'a>(r: &'a Value, name: &str, empty: &'a str) -> &'a str {
    match field(r, name) {
        "" => empty,
        x => x,
    }
}

fn state(l: Look, x: &str) -> &str {
    match x {
        "available" => l.t("在位", "Online"),
        "metadata" => l.t("仅文件名", "Name only"),
        "changed" => l.t("旧版本", "Earlier"),
        "missing" => l.t("位置缺失", "Missing"),
        "directory" => l.t("目录", "Folder"),
        _ => label(l, x),
    }
}

fn certification(l: Look, r: &Value) -> &'static str {
    if r["conflict"] == 1 {
        l.t("有差异", "Conflict")
    } else if r["official"] == 1 {
        l.t("已核实", "Verified")
    } else {
        l.t("待核实", "Unverified")
    }
}

impl Deck<'_> {
    fn shelf_nav(&mut self, f: &mut Frame, rect: Rect, caption: &str) {
        if rect.is_empty() {
            return;
        }
        let l = self.old.look;
        let r = l.box_in(f, rect, caption, self.view.zone == Zone::Nav);
        let start = offset(self.view.side, self.view.docs.len(), r.height as usize);
        for (y, index) in (start..self.view.docs.len())
            .take(r.height as usize)
            .enumerate()
        {
            let row = &self.view.docs[index];
            let active = index == self.view.side;
            let style = if active { l.selected() } else { l.panel() };
            let name = match row["virtual"].as_u64() {
                Some(0) => path(title(row), r.width.saturating_sub(1)),
                Some(3) => label(l, title(row)).to_owned(),
                _ => title(row).to_owned(),
            };
            line(f, r, y as u16, style);
            cell(f, r, 0, y as u16, r.width, &name, style);
            self.hit(
                part(r, 0, y as u16, r.width, 1),
                Hit::Select(Zone::Nav, index),
            );
        }
    }

    fn sources(&mut self, f: &mut Frame, r: Rect, mut lines: Vec<String>) {
        if r.is_empty() {
            return;
        }
        let l = self.old.look;
        let v = &self.view;
        let d = &v.detail;
        let mut actions = vec![];
        if !array(d, "links").is_empty() {
            lines.push(String::new());
            for (i, x) in array(d, "links").iter().enumerate() {
                actions.push((lines.len(), See(i)));
                lines.push(format!("{}  {}", icons::LINK, title(x)));
            }
        }
        if v.page == Page::Library && d["kind"] == "file" {
            let method = field(d, "method");
            if !method.is_empty() {
                lines.push(format!("{}   {method}", l.t("提取", "Read")));
            }
            for x in array(d, "versions") {
                lines.push(format!(
                    "{}   {}",
                    state(l, field(x, "state")),
                    field(x, "content_hash")
                        .chars()
                        .take(12)
                        .collect::<String>()
                ));
            }
        }
        let files = array(d, "files");
        if !files.is_empty() {
            lines.push(String::new());
            lines.push(if v.page == Page::Library && files.len() > 1 {
                format!(
                    "{}  {}  {}",
                    l.t("同内容", "Identical"),
                    files.len(),
                    l.t("个位置", "locations")
                )
            } else {
                l.t("原件", "Originals").into()
            });
            for (i, item) in files.iter().enumerate() {
                let prefix = if v.shelf.split && item["notice"] == 0 {
                    "−"
                } else if item["notice"] == 1 {
                    "◆"
                } else {
                    "›"
                };
                actions.push((lines.len(), Choose(i)));
                lines.push(format!(
                    "{prefix} {}",
                    path(field(item, "path"), r.width.saturating_sub(2))
                ));
            }
        }
        let mut parts = vec![];
        for (i, s) in lines.iter().enumerate() {
            let op = actions.iter().find(|(j, _)| *j == i).map(|v| v.1);
            let style = if op.is_some() {
                l.ice()
            } else if i == 0 {
                l.gold()
            } else {
                l.panel()
            };
            for text in wrap(s, r.width) {
                parts.push((text, style, op))
            }
        }
        let start = self
            .view
            .scroll
            .min(parts.len().saturating_sub(r.height as usize));
        self.view.scroll = start;
        for (y, (text, style, op)) in parts
            .into_iter()
            .skip(start)
            .take(r.height as usize)
            .enumerate()
        {
            cell(f, r, 0, y as u16, r.width, &text, style);
            if let Some(op) = op {
                self.hit(
                    part(r, 0, y as u16, r.width, 1),
                    Hit::Act(Action::Archive(op)),
                );
            }
        }
    }
    fn archive_button(&mut self, f: &mut Frame, r: Rect, caption: &str, op: Op, active: bool) {
        let l = self.old.look;
        let style = if active { l.badge() } else { l.ice() };
        cell(f, r, 0, 0, r.width, caption, style);
        self.hit(r, Hit::Act(Action::Archive(op)));
    }

    pub(in crate::ui::acropolis) fn library(&mut self, f: &mut Frame, g: Grid) {
        let l = self.old.look;
        let mode = self.view.shelf.mode;
        self.shelf_nav(
            f,
            g.nav,
            if mode == 0 {
                l.t("1 授权目录", "1 Roots")
            } else {
                l.t("1 收藏", "1 Collections")
            },
        );
        if !g.main.is_empty() {
            let r = l.box_in(
                f,
                g.main,
                format!("{}  {}", l.t("2 图书馆", "2 Library"), self.view.query).trim_end(),
                self.view.zone == Zone::Main,
            );
            let names = if l.en {
                ["Location", "Project", "Year", "Kind"]
            } else {
                ["实际目录", "项目", "年份", "类型"]
            };
            let w = (r.width / 5).min(11);
            for (i, s) in names.into_iter().enumerate() {
                self.archive_button(f, part(r, i as u16 * w, 0, w, 1), s, Mode(i), mode == i);
            }
            self.archive_button(
                f,
                part(r, w * 4, 0, 10, 1),
                l.t("操作", "Actions"),
                More,
                false,
            );
            let here = if mode == 0 {
                path(&self.view.shelf.folder, r.width)
            } else {
                self.view
                    .docs
                    .iter()
                    .find(|x| x["id"] == self.view.shelf.root)
                    .map(|x| label(l, title(x)).to_owned())
                    .unwrap_or_default()
            };
            cell(f, r, 0, 2, r.width, &here, l.gold());
            if self.view.rows.is_empty() {
                let empty = if mode == 0 && self.view.docs.is_empty() {
                    l.t("r  登记目录", "r  Add folder")
                } else {
                    l.t("此处暂无内容", "Nothing here")
                };
                cell(f, r, 0, 4, r.width, empty, l.soft());
            }
            let count = r.height.saturating_sub(4) as usize;
            let start = offset(self.view.pos, self.view.rows.len(), count);
            for (j, i) in (start..self.view.rows.len()).take(count).enumerate() {
                let row = &self.view.rows[i];
                let y = j as u16 + 4;
                let dir = row["kind"] == "directory";
                let glyph = if dir {
                    icons::FOLDER
                } else if row["kind"] == "file" {
                    icons::PAGE
                } else {
                    icons::BOOKS
                };
                let style = if i == self.view.pos {
                    l.selected()
                } else if dir {
                    l.ice()
                } else {
                    l.panel()
                };
                let extra = state(l, value(row, "state", field(row, "kind")));
                line(f, r, y, style);
                let depth = (row["depth"].as_u64().unwrap_or(0) * 2)
                    .min(r.width.saturating_sub(24) as u64) as u16;
                cell(f, r, depth, y, 3, glyph, style);
                cell(
                    f,
                    r,
                    depth + 3,
                    y,
                    r.width.saturating_sub(15 + depth),
                    title(row),
                    style,
                );
                cell(
                    f,
                    r,
                    r.width.saturating_sub(11),
                    y,
                    11,
                    extra,
                    if i == self.view.pos { style } else { l.soft() },
                );
                self.hit(part(r, 0, y, r.width, 1), Hit::Select(Zone::Main, i));
            }
        }
        if !g.detail.is_empty() {
            let r = l.box_in(
                f,
                g.detail,
                l.t("3 原件", "3 Inspector"),
                self.view.zone == Zone::Side,
            );
            let d = &self.view.detail;
            let mut lines = vec![title(d).into()];
            if d["kind"] == "file" {
                lines.extend([
                    state(l, field(d, "state")).into(),
                    field(d, "path").into(),
                    field(d, "last_seen").into(),
                    String::new(),
                ]);
                lines.extend(preview(l, d).lines().map(str::to_owned));
                if !field(d, "locator").is_empty() {
                    lines.push(field(d, "locator").into());
                }
            } else {
                lines.extend([field(d, "path").into(), field(d, "summary").into()]);
            }
            self.sources(f, r, lines);
        }
    }

    pub(in crate::ui::acropolis) fn museum(&mut self, f: &mut Frame, g: Grid) {
        let l = self.old.look;
        self.shelf_nav(f, g.nav, l.t("1 年份 / 专题", "1 Years / Tags"));
        let expanded = self.view.shelf.expanded || self.view.zone == Zone::Side;
        let main = if expanded || g.detail.is_empty() {
            g.main
        } else {
            g.main.union(g.detail)
        };
        if !main.is_empty() {
            let total = self.view.rows.len();
            let verified = self.view.rows.iter().filter(|r| r["official"] == 1).count();
            let header = if expanded {
                l.t("2 展品", "2 Exhibit").to_string()
            } else {
                format!(
                    "2 {}   {} {}    {} {}",
                    l.t("博物馆", "Museum"),
                    l.t("核实", "Verified"),
                    verified,
                    l.t("其余", "Other"),
                    total - verified
                )
            };
            let r = l.box_in(f, main, &header, self.view.zone == Zone::Main);
            self.archive_button(
                f,
                part(r, 0, 0, 14, 1),
                l.t("材料清单", "Materials"),
                Materials,
                false,
            );
            self.archive_button(
                f,
                part(r, 15, 0, 13, 1),
                l.t("操作", "Actions"),
                More,
                false,
            );
            if total == 0 {
                cell(
                    f,
                    r,
                    0,
                    3,
                    r.width,
                    l.t("暂无展品", "No exhibits"),
                    l.soft(),
                );
            } else if expanded {
                let row = self.current();
                let mut lines = vec![
                    title(row).into(),
                    value(row, "date_value", l.t("日期未知", "Undated")).into(),
                    String::new(),
                ];
                for (k, cn, en) in [
                    ("role", "角色", "Role"),
                    ("contribution", "贡献", "Contribution"),
                    ("stage", "阶段", "Stage"),
                ] {
                    lines.push(format!("{}   {}", l.t(cn, en), value(row, k, "—")));
                }
                lines.extend([
                    String::new(),
                    field(row, "summary").into(),
                    String::new(),
                    certification(l, row).into(),
                    field(&self.view.detail, "summary_verified").into(),
                ]);
                for (y, s) in (2..r.height).zip(lines.iter().flat_map(|s| wrap(s, r.width))) {
                    cell(
                        f,
                        r,
                        0,
                        y,
                        r.width,
                        &s,
                        if y == 2 { l.gold() } else { l.panel() },
                    );
                }
            } else {
                let cols = if r.width >= 104 {
                    3
                } else if r.width >= 80 {
                    2
                } else {
                    1
                };
                let height = 7;
                let rows = (r.height.saturating_sub(1) / height).max(1);
                let first =
                    offset(self.view.pos / cols, total.div_ceil(cols), rows as usize) * cols;
                for i in first..total.min(first + rows as usize * cols) {
                    let row = &self.view.rows[i];
                    let x = (i - first) % cols;
                    let y = (i - first) / cols;
                    let w = r.width / cols as u16;
                    let panel = part(
                        r,
                        w * x as u16,
                        1 + y as u16 * height,
                        if x + 1 == cols { r.width } else { w },
                        height,
                    );
                    let active = i == self.view.pos;
                    let mut title = title(row).to_owned();
                    if row["featured"] == 1 {
                        title.insert_str(0, "★ ");
                    }
                    let b = l.box_in(f, panel, &title, active);
                    let state = certification(l, row);
                    let date = value(row, "date_value", l.t("日期未知", "Undated"));
                    let role = value(row, "role", "—");
                    let skill = value(row, "contribution", "—");
                    let tag = if row["collected"] == 1 { "  ✓" } else { "" };
                    cell(
                        f,
                        b,
                        0,
                        0,
                        b.width,
                        &format!("{date}   {}{tag}", label(l, field(row, "kind"))),
                        l.ice(),
                    );
                    cell(
                        f,
                        b,
                        0,
                        1,
                        b.width,
                        &format!("{}  {role}", l.t("角色", "Role")),
                        l.panel(),
                    );
                    cell(
                        f,
                        b,
                        0,
                        2,
                        b.width,
                        &format!("{}  {skill}", l.t("贡献", "Work")),
                        l.panel(),
                    );
                    cell(
                        f,
                        b,
                        0,
                        4,
                        b.width,
                        &format!("{state}   {}", field(row, "stage")),
                        if row["official"] == 1 {
                            l.good()
                        } else {
                            l.soft()
                        },
                    );
                    self.hit(panel, Hit::Select(Zone::Main, i));
                }
            }
        }
        if expanded && !g.detail.is_empty() {
            let r = l.box_in(
                f,
                g.detail,
                l.t("3 材料", "3 Sources"),
                self.view.zone == Zone::Side,
            );
            let d = &self.view.detail;
            let mut lines = vec![];
            if !self.id().is_empty() {
                for n in array(d, "neighbors") {
                    lines.push(format!("{}   {}", field(n, "relation"), title(n)));
                }
                for item in array(d, "evidence") {
                    let tag = if item["conflict"] == 1 {
                        l.t("冲突", "Conflict")
                    } else {
                        label(l, field(item, "review_state"))
                    };
                    lines.push(format!(
                        "{}   {}   {tag}",
                        mat::label(field(item, "field")),
                        field(item, "value")
                    ));
                    if !field(item, "locator").is_empty() {
                        lines.push(field(item, "locator").into())
                    }
                }
                for (k, cn, en) in [
                    ("role", "角色", "Role"),
                    ("contribution", "贡献", "Work"),
                    ("date_value", "日期", "Date"),
                ] {
                    if field(self.current(), k).is_empty() {
                        lines.push(format!("{}   {}", l.t("未核实", "Missing"), l.t(cn, en)))
                    }
                }
                if array(d, "files").is_empty() {
                    lines.push(l.t("未关联原件", "No original").into())
                }
            }
            self.sources(f, r, lines);
        }
    }

    pub(in crate::ui::acropolis) fn review(&mut self, f: &mut Frame, g: Grid) {
        let l = self.old.look;
        if !g.nav.is_empty() {
            let caption = if self.view.shelf.history {
                l.t("1 历史材料", "1 History")
            } else {
                l.t("1 材料", "1 Queue")
            };
            let r = l.box_in(f, g.nav, caption, self.view.zone == Zone::Nav);
            let n = r.height as usize / 2;
            let pos = self.view.pos;
            let start = offset(pos, self.view.rows.len(), n);
            for (j, i) in (start..self.view.rows.len()).take(n).enumerate() {
                let item = &self.view.rows[i];
                let y = j as u16 * 2;
                let flag = if item["conflict"] == 1 {
                    l.t("字段差异", "Conflict")
                } else if item["case"] == 1 {
                    l.t("新材料", "Evidence")
                } else if item["suggestion"] == 1 {
                    l.t("建议", "Suggestion")
                } else {
                    field(item, "reason")
                };
                let style = if i == pos { l.selected() } else { l.panel() };
                line(f, r, y, style);
                cell(f, r, 0, y, r.width, title(item), style);
                cell(
                    f,
                    r,
                    1,
                    y + 1,
                    r.width,
                    flag,
                    if item["conflict"] == 1 {
                        l.warn()
                    } else {
                        l.soft()
                    },
                );
                self.hit(part(r, 0, y, r.width, 2), Hit::Select(Zone::Nav, i));
            }
        }
        if !g.main.is_empty() {
            let r = l.box_in(
                f,
                g.main,
                l.t("2 材料审核", "2 Review"),
                self.view.zone == Zone::Main,
            );
            let row = self.current();
            let view = &self.view;
            let fields = items(&view.detail);
            let n = view.shelf.marks.len();
            let plan = row["case"] == 1;
            let footer = r.height.saturating_sub(2);
            if row.is_null() {
                cell(
                    f,
                    r,
                    0,
                    1,
                    r.width,
                    l.t("没有待核材料", "No pending material"),
                    l.soft(),
                );
            } else if plan {
                let before = &view.detail["before"];
                let heading = if before.is_null() {
                    format!("{}   {}", l.t("新增", "New"), title(row))
                } else {
                    format!("{}    {}", title(before), field(before, "date_value"))
                };
                cell(f, r, 0, 0, r.width, &heading, l.gold());
                let room = r.width.saturating_sub(16) / 2;
                cell(f, r, 3, 2, 9, l.t("字段", "Field"), l.ice());
                cell(f, r, 12, 2, room, l.t("当前", "Current"), l.ice());
                cell(f, r, 13 + room, 2, room, l.t("建议", "Proposed"), l.ice());
                let count = footer.saturating_sub(5) as usize;
                let start = offset(view.side, fields.len(), count);
                let mut clicks = Vec::new();
                for (j, i) in (start..fields.len()).take(count).enumerate() {
                    let field_row = &fields[i];
                    let y = j as u16 + 3;
                    let conflict = field_row["conflict"] == true;
                    let same = field_row["same"] == true;
                    let mark = if conflict {
                        " !"
                    } else if same {
                        " ="
                    } else if view.shelf.marks.contains(&i) {
                        "[x]"
                    } else {
                        "[ ]"
                    };
                    let style = if i == view.side {
                        l.selected()
                    } else if conflict {
                        l.warn()
                    } else {
                        l.panel()
                    };
                    line(f, r, y, style);
                    cell(f, r, 0, y, 3, mark, style);
                    cell(f, r, 4, y, 8, mat::label(field(field_row, "field")), style);
                    cell(f, r, 12, y, room, value(field_row, "current", "—"), style);
                    cell(
                        f,
                        r,
                        13 + room,
                        y,
                        room,
                        field(field_row, "proposed"),
                        style,
                    );
                    clicks.push((
                        part(r, 0, y, r.width, 1),
                        Hit::Act(Action::Archive(Toggle(i))),
                    ));
                }
                if fields.iter().any(|r| r["conflict"] == true) {
                    cell(
                        f,
                        r,
                        0,
                        footer.saturating_sub(2),
                        r.width,
                        l.t("!  冲突项保留原值", "!  Conflicts left intact"),
                        l.warn(),
                    );
                }
                self.hits.extend(clicks);
            } else {
                let mut lines = self.record_lines(&self.view.detail);
                lines.insert(0, field(row, "reason").into());
                self.lines(f, part(r, 0, 0, r.width, footer), &lines);
            }
            if plan {
                let impact = if l.en {
                    format!("Records {}   Fields {n}   Originals 0", usize::from(n > 0))
                } else {
                    format!("档案 {}    字段 {n}    原件改动 0", usize::from(n > 0))
                };
                cell(f, r, 0, footer, r.width, &impact, l.soft());
            }
            self.archive_button(
                f,
                part(r, 0, footer + 1, 12, 1),
                l.t("操作", "Actions"),
                More,
                false,
            );
            self.archive_button(
                f,
                part(r, 13, footer + 1, 12, 1),
                l.t("历史", "History"),
                History,
                false,
            );
            if plan && !self.view.shelf.history {
                self.archive_button(
                    f,
                    part(r, 26, footer + 1, 16, 1),
                    l.t("预览变更", "Preview"),
                    Preview,
                    n > 0,
                );
            }
        }
        if !g.detail.is_empty() {
            let r = l.box_in(
                f,
                g.detail,
                l.t("3 来源", "3 Provenance"),
                self.view.zone == Zone::Side,
            );
            let d = &self.view.detail;
            let mut lines = vec![];
            if self.current()["case"] == 1 {
                lines.push(field(d, "locator").into());
                lines.push(String::new());
                lines.extend(field(d, "snippet").lines().map(str::to_owned));
                lines.extend([
                    String::new(),
                    field(d, "rule").into(),
                    field(d, "fingerprint").chars().take(16).collect::<String>(),
                ]);
                if let Some(fact) = items(d).get(self.view.side) {
                    if fact["current"] != fact["previous"] && !field(fact, "previous").is_empty() {
                        lines.push(format!(
                            "{}   {}",
                            l.t("原值", "Prior"),
                            field(fact, "previous")
                        ));
                    }
                }
            } else {
                for k in ["title", "subject", "locator", "snippet", "path", "reason"] {
                    if !field(d, k).is_empty() {
                        lines.push(field(d, k).into());
                    }
                }
            }
            self.sources(f, r, lines);
        }
    }
}
