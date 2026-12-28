use super::*;
use Op::*;

fn section(l: Look, row: &Value) -> &'static str {
    if row["status"] == "completed" {
        l.t("已结束", "Closed")
    } else if row["status"] == "paused" {
        l.t("受阻", "Blocked")
    } else if row["tries"].as_u64().unwrap_or(0) > 1 {
        l.t("复测", "Retest")
    } else {
        l.t("进行中", "Active")
    }
}
fn event(l: Look, row: &Value) -> &str {
    let code = text(row, "action", field(row, "kind"));
    match code {
        "failure" => l.t("失败", "Failure"),
        "import" => l.t("入库", "Import"),
        "question" => l.t("提问", "Question"),
        "attempt" => l.t("尝试", "Attempt"),
        "created" => l.t("录入", "Created"),
        "active" if row["kind"] == "project" => l.t("项目", "Project"),
        _ => label(l, code),
    }
}

impl Deck<'_> {
    fn mem_action(&mut self, f: &mut Frame, r: Rect, name: &str, op: Op, active: bool) {
        let l = self.old.look;
        cell(
            f,
            r,
            0,
            0,
            r.width,
            name,
            if active { l.badge() } else { l.ice() },
        );
        self.hit(r, Hit::Act(Action::Recall(op)));
    }
    fn node_list(&mut self, f: &mut Frame, area: Rect) {
        if area.is_empty() {
            return;
        }
        let research = self.view.page == Page::Research;
        let l = self.old.look;
        let caption = if research {
            l.t("1 研究问题", "1 Questions")
        } else {
            l.t("1 节点", "1 Nodes")
        };
        let r = l.box_in(f, area, caption, self.view.zone == Zone::Nav);
        let cap = r.height as usize / 2;
        let start = offset(self.view.pos, self.view.rows.len(), cap);
        for (j, i) in (start..self.view.rows.len()).take(cap).enumerate() {
            let item = &self.view.rows[i];
            let y = j as u16 * 2;
            let active = i == self.view.pos;
            let style = if active { l.selected() } else { l.panel() };
            let category = if research {
                section(l, item)
            } else if item["loose"] == 1 {
                l.t("未分类", "Unfiled")
            } else {
                label(l, field(item, "kind"))
            };
            let prefix = if !array(item, "clues").is_empty() {
                "◆ "
            } else {
                ""
            };
            line(f, r, y, style);
            cell(f, r, 0, y, r.width, title(item), style);
            cell(
                f,
                r,
                1,
                y + 1,
                r.width,
                &format!("{prefix}{category}"),
                if active { l.ice() } else { l.soft() },
            );
            self.hit(part(r, 0, y, r.width, 2), Hit::Select(Zone::Nav, i));
        }
    }

    pub(in crate::ui::acropolis) fn research(&mut self, f: &mut Frame, g: Grid) {
        self.node_list(f, g.nav);
        let l = self.old.look;
        if !g.main.is_empty() {
            let r = l.box_in(
                f,
                g.main,
                l.t("2 科研", "2 Research"),
                self.view.zone == Zone::Main,
            );
            let actions = self.study_actions();
            let w = (r.width / actions.len() as u16).min(11);
            for (i, (name, op)) in actions.iter().enumerate() {
                self.mem_action(
                    f,
                    part(r, w * i as u16, 0, w, 1),
                    name,
                    *op,
                    self.view.side == i && self.view.zone == Zone::Main,
                );
            }
            let row = self.current();
            let d = &self.view.detail;
            let clue = self.clue();
            if row.is_null() {
                cell(
                    f,
                    r,
                    0,
                    3,
                    r.width,
                    l.t("还没有研究问题", "No questions"),
                    l.soft(),
                );
            } else {
                let badge = section(l, row);
                let t = format!("{}    {badge}", title(row));
                cell(f, r, 0, 2, r.width, &t, l.gold());
                let previous = text(row, "previous", text(row, "summary", "—"));
                let need = text(row, "required", field(row, "equipment"));
                let note = field(row, "blocker");
                let steps = text(row, "next_step", text(row, "draft", "—"));
                for (i, (cn, en, content)) in [
                    ("上次", "Last", previous),
                    ("受阻", "Block", note),
                    ("所缺", "Need", need),
                    ("下一步", "Next", steps),
                ]
                .iter()
                .enumerate()
                {
                    let y = i as u16 + 4;
                    cell(f, r, 0, y, 8, l.t(cn, en), l.ice());
                    cell(
                        f,
                        r,
                        9,
                        y,
                        r.width,
                        if content.is_empty() { "—" } else { content },
                        l.panel(),
                    );
                }
                let mut y = 9;
                if !clue.is_null() && !self.view.recall.history {
                    let mid = r.width / 2;
                    cell(
                        f,
                        r,
                        0,
                        y,
                        mid,
                        l.t("原条件", "Earlier conditions"),
                        l.ice(),
                    );
                    cell(
                        f,
                        r,
                        mid,
                        y,
                        r.width,
                        l.t("新材料", "New evidence"),
                        l.ice(),
                    );
                    let w = mid.saturating_sub(2);
                    for (x, key) in [(0, "condition"), (mid, "excerpt")] {
                        for (n, s) in wrap(field(clue, key), w).iter().take(3).enumerate() {
                            cell(f, r, x, y + 1 + n as u16, w, s, l.panel());
                        }
                    }
                    cell(f, r, 0, y + 4, r.width, field(clue, "assessment"), l.gold());
                    cell(f, r, 0, y + 5, r.width, field(clue, "locator"), l.soft());
                    y += 7;
                }
                let attempts = array(d, "attempts");
                let header = format!("{}    {}", l.t("尝试记录", "Attempts"), attempts.len());
                cell(f, r, 0, y, r.width, &header, l.ice());
                for (n, a) in attempts
                    .iter()
                    .take(r.height.saturating_sub(y + 1) as usize)
                    .enumerate()
                {
                    cell(
                        f,
                        r,
                        0,
                        y + 1 + n as u16,
                        12,
                        field(a, "date_value"),
                        l.soft(),
                    );
                    cell(
                        f,
                        r,
                        12,
                        y + 1 + n as u16,
                        r.width,
                        field(a, "body"),
                        l.panel(),
                    );
                }
            }
        }
        if !g.detail.is_empty() {
            let header = if self.view.recall.history {
                l.t("3 尝试记录", "3 Attempts")
            } else {
                l.t("3 依据", "3 Sources")
            };
            let r = l.box_in(f, g.detail, header, self.view.zone == Zone::Side);
            let d = &self.view.detail;
            let mut lines = vec![];
            if self.view.recall.history {
                for row in array(d, "attempts") {
                    for key in [
                        "date_value",
                        "body",
                        "condition",
                        "locator",
                        "assessment",
                        "path",
                    ] {
                        if !field(row, key).is_empty() {
                            lines.push(field(row, key).into());
                        }
                    }
                    lines.push(String::new());
                }
            } else {
                let current = self.current();
                if !field(current, "revisit_on").is_empty() {
                    lines.push(format!(
                        "{}    {}",
                        l.t("复查", "Review"),
                        field(current, "revisit_on")
                    ));
                }
                if !field(current, "draft").is_empty() {
                    lines.push(format!(
                        "{}    {}",
                        l.t("草稿", "Draft"),
                        field(current, "draft")
                    ));
                }
                let clue = self.clue();
                if !clue.is_null() {
                    lines.extend([
                        field(clue, "locator").into(),
                        field(clue, "excerpt").into(),
                        field(clue, "path").into(),
                        String::new(),
                    ]);
                }
                lines.extend(self.record_lines(d));
                for item in array(d, "neighbors") {
                    lines.push(format!("{}  {}", field(item, "relation"), title(item)));
                }
                for e in array(d, "events") {
                    lines.push(format!("{}  {}", field(e, "date_value"), event(l, e)));
                }
            }
            self.lines(f, r, &lines);
        }
    }

    pub(in crate::ui::acropolis) fn palace(&mut self, f: &mut Frame, g: Grid) {
        self.node_list(f, g.nav);
        let l = self.old.look;
        if !g.main.is_empty() {
            let r = l.box_in(
                f,
                g.main,
                l.t("2 思想宫殿", "2 Palace"),
                self.view.zone == Zone::Main,
            );
            for (i, (name, op)) in [
                ("关系", Relations),
                ("建议", Inferred),
                (
                    "关联",
                    if self.view.recall.mentions.is_some() {
                        LinkMention
                    } else {
                        Form(Input::Seek)
                    },
                ),
                ("提及", Mentions),
                ("操作", More),
            ]
            .into_iter()
            .enumerate()
            {
                self.mem_action(
                    f,
                    part(r, i as u16 * 10, 0, 9, 1),
                    name,
                    op,
                    if self.view.recall.mentions.is_some() {
                        op == Mentions
                    } else {
                        op == Inferred && self.view.recall.suggested
                    },
                );
            }
            let v = &self.view;
            let trail = v
                .recall
                .trail
                .iter()
                .rev()
                .take(4)
                .rev()
                .map(|(_, t)| t.as_str())
                .collect::<Vec<_>>()
                .join("  ›  ");
            let row = self.current();
            let breadcrumb = if trail == title(row) {
                format!("‹  {trail}")
            } else {
                trail
            };
            cell(f, r, 0, 2, r.width, &breadcrumb, l.soft());
            let empty = if row.is_null() {
                l.t("Ctrl+N  速记", "Ctrl+N  New note")
            } else {
                title(row)
            };
            cell(f, r, 0, 3, r.width, empty, l.gold());
            if !field(row, "summary").is_empty() && field(row, "summary") != title(row) {
                cell(f, r, 0, 4, r.width, field(row, "summary"), l.panel());
            }
            let active = v.side;
            let total = v.docs.len();
            let expanded = v.recall.expanded;
            let n = if expanded { total } else { total.min(8) };
            if n == 0 && !row.is_null() {
                cell(
                    f,
                    r,
                    0,
                    7,
                    r.width,
                    if v.recall.mentions.is_some() {
                        l.t("暂无提及", "No mentions")
                    } else {
                        l.t("l  关联节点", "l  Link another node")
                    },
                    l.ice(),
                );
            }
            let cap = r.height.saturating_sub(9) as usize;
            let start = offset(active, n, cap);
            for (j, i) in (start..n).take(cap).enumerate() {
                let node = &self.view.docs[i];
                let mentioned = node["mention"].is_string();
                let proposed = !mentioned && node["confirmed"] != 1;
                let arrow = match (field(node, "direction"), proposed) {
                    ("in", true) => "←┄",
                    ("in", false) => "←─",
                    (_, true) => "┄→",
                    _ => "─→",
                };
                let y = 6 + j as u16;
                let style = if i == active {
                    l.selected()
                } else if proposed {
                    l.soft()
                } else {
                    l.panel()
                };
                let hint = if proposed {
                    l.t("建议 ", "Suggestion ")
                } else {
                    ""
                };
                let label = if mentioned {
                    format!("  {}    {}", label(l, field(node, "kind")), title(node))
                } else {
                    format!(
                        "  {arrow}  {hint}{}    {}",
                        field(node, "relation"),
                        title(node)
                    )
                };
                line(f, r, y, style);
                cell(f, r, 0, y, r.width, &label, style);
                self.hit(part(r, 0, y, r.width, 1), Hit::Select(Zone::Main, i));
            }
            if total > 8 {
                let more = if expanded {
                    "收起".into()
                } else {
                    format!("其余  {}", total - 8)
                };
                self.mem_action(
                    f,
                    part(r, 0, r.height.saturating_sub(2), 15, 1),
                    &more,
                    Expand,
                    false,
                );
            }
        }
        if !g.detail.is_empty() {
            let r = l.box_in(
                f,
                g.detail,
                if self.view.recall.mentions.is_some() {
                    l.t("3 提到这里", "3 Mentions")
                } else {
                    l.t("3 原文 / 关系", "3 Source / Link")
                },
                self.view.zone == Zone::Side,
            );
            if self.view.recall.mentions.is_some() {
                if let Some(edge) = self.view.docs.get(self.view.side) {
                    let lines = vec![
                        title(edge).into(),
                        String::new(),
                        field(edge, "basis").into(),
                    ];
                    self.lines(f, r, &lines);
                }
                return;
            }
            let row = self.current();
            let mut lines = vec![title(row).into()];
            if field(row, "summary") != title(row) {
                lines.push(field(row, "summary").into());
            }
            if !field(row, "anchor").is_empty() {
                lines.push(field(row, "anchor").into());
            }
            if let Some(edge) = self.view.docs.get(self.view.side) {
                let (a, b) = if edge["direction"] == "in" {
                    (title(edge), title(row))
                } else {
                    (title(row), title(edge))
                };
                lines.extend([
                    String::new(),
                    format!("{a}  →  {}  →  {b}", field(edge, "relation")),
                    field(edge, "basis").into(),
                ]);
                if edge["confirmed"] != 1 {
                    lines.push(l.t("建议", "Suggested").into());
                }
                let summary = field(edge, "summary");
                if title(edge) != summary && !summary.contains(field(edge, "basis")) {
                    lines.push(summary.into());
                }
            }
            self.lines(f, r, &lines);
        }
    }

    pub(in crate::ui::acropolis) fn timeline(&mut self, f: &mut Frame, g: Grid) {
        let l = self.old.look;
        let book = !self.view.recall.year.is_empty();
        let batch = !self.view.recall.batch.is_empty();
        if !g.nav.is_empty() {
            let r = l.box_in(
                f,
                g.nav,
                l.t("1 目录", "1 Index"),
                self.view.zone == Zone::Nav,
            );
            let n = self.view.docs.len();
            let start = offset(self.view.side, n, r.height as usize);
            for (j, i) in (start..n).take(r.height as usize).enumerate() {
                let style = if i == self.view.side {
                    l.selected()
                } else {
                    l.panel()
                };
                line(f, r, j as u16, style);
                cell(f, r, 0, j as u16, r.width, title(&self.view.docs[i]), style);
                self.hit(part(r, 0, j as u16, r.width, 1), Hit::Select(Zone::Nav, i));
            }
        }
        if !g.main.is_empty() {
            let name = if book {
                format!("2 {}   {}", self.view.recall.year, l.t("年鉴", "Yearbook"))
            } else if batch {
                format!("2 {}   {}", self.view.recall.batch, l.t("入库", "Import"))
            } else {
                l.t("2 时间线", "2 Timeline").to_owned()
            };
            let r = l.box_in(f, g.main, &name, self.view.zone == Zone::Main);
            if !book && !batch {
                let w = (r.width / 7).min(12);
                for (i, (name, op)) in [
                    ("事件", Time(0)),
                    ("录入", Time(1)),
                    ("工作", Time(2)),
                    ("年", Zoom(0)),
                    ("月", Zoom(1)),
                    ("日", Zoom(2)),
                    ("年鉴", Annual),
                ]
                .into_iter()
                .enumerate()
                {
                    let on = op == Time(self.view.recall.mode) || op == Zoom(self.view.recall.zoom);
                    self.mem_action(f, part(r, i as u16 * w, 0, w, 1), name, op, on);
                }
            }
            if self.view.rows.is_empty() {
                cell(f, r, 0, 2, r.width, l.t("暂无记录", "No entries"), l.soft());
            }
            let cap = r.height.saturating_sub(2) as usize;
            let start = offset(self.view.pos, self.view.rows.len(), cap);
            for (j, i) in (start..self.view.rows.len()).take(cap).enumerate() {
                let row = &self.view.rows[i];
                let date = if book {
                    field(row, "section").to_owned()
                } else if batch {
                    format!("{:03}", i + 1)
                } else if let Some(t) = row["touched"].as_i64() {
                    chrono::DateTime::from_timestamp(t, 0)
                        .map(|d| {
                            d.with_timezone(&chrono::Local)
                                .format("%m-%d %H:%M")
                                .to_string()
                        })
                        .unwrap_or_default()
                } else {
                    text(row, "date_value", l.t("日期未知", "Undated")).to_owned()
                };
                let y = j as u16 + 2;
                let active = i == self.view.pos;
                let style = if active { l.selected() } else { l.panel() };
                line(f, r, y, style);
                let name = if row["kind"] == "import" {
                    format!("{}  {}", title(row), row["amount"])
                } else if row["action"] == "attempt" {
                    format!("{}  {}", title(row), field(row, "summary"))
                } else {
                    title(row).to_owned()
                };
                cell(f, r, 0, y, 12, &date, if active { style } else { l.ice() });
                cell(
                    f,
                    r,
                    13,
                    y,
                    10,
                    event(l, row),
                    if active { style } else { l.soft() },
                );
                cell(f, r, 24, y, r.width, &name, style);
                self.hit(part(r, 0, y, r.width, 1), Hit::Select(Zone::Main, i));
            }
        }
        if !g.detail.is_empty() {
            let r = l.box_in(
                f,
                g.detail,
                l.t("3 事件出处", "3 Context"),
                self.view.zone == Zone::Side,
            );
            let row = self.current();
            let mut lines: Vec<String> = vec![title(row).into()];
            if !row.is_null() {
                if book && row["official"] == 1 {
                    lines.push(l.t("已核实", "Verified").into());
                }
                for key in [
                    "date_value",
                    "summary",
                    "facts",
                    "attempt",
                    "trace",
                    "locator",
                ] {
                    let content = field(row, key);
                    if !content.is_empty() && !lines.iter().any(|s| s == content) {
                        lines.push(content.into());
                    }
                }
                if !book && !batch && row["touched"].is_null() {
                    let time = bucket(&self.view, row);
                    if time.contains("未知") {
                        lines.push(time);
                    }
                }
                for item in array(&self.view.detail, "files") {
                    lines.push(field(item, "path").into());
                }
            }
            self.lines(f, r, &lines);
        }
    }
}
