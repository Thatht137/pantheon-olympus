use super::*;
use Op::*;

impl Deck<'_> {
    pub(in crate::ui::acropolis) fn study_actions(&self) -> Vec<(&'static str, Op)> {
        if self.view.rows.is_empty() {
            return vec![("新问题", Form(Input::New)), ("目录", Scopes)];
        }
        let mut buttons = vec![("新尝试", Form(Input::Attempt))];
        if !self.clue().is_null() {
            buttons.extend([("原文", Source), ("无关", Ignore), ("稍后", Later)]);
        }
        buttons.extend([("历史", History), ("操作", More)]);
        buttons
    }
    pub(in crate::ui::acropolis) fn recall_menu(&self) -> Vec<(String, Action)> {
        let v = &self.view;
        let mut ops: Vec<(&str, Op)> = vec![];
        match v.page {
            Page::Research => {
                if !self.id().is_empty() {
                    ops.extend(
                        self.study_actions()
                            .into_iter()
                            .filter(|(_, op)| *op != More),
                    );
                    if self.current()["status"] == "paused" {
                        ops.extend([("恢复进行", Status("active")), ("复查已索引材料", Rescan)]);
                    } else if self.current()["status"] == "completed" {
                        ops.push(("恢复进行", Status("active")));
                    } else {
                        ops.push(("只暂停", Status("paused")));
                    }
                    ops.extend([
                        ("受阻原因", Form(Input::Blocker)),
                        ("尚缺条件", Form(Input::Required)),
                        ("复查日期", Form(Input::Date)),
                        ("下一步", Form(Input::Next)),
                        ("查看档案", Inspect),
                        ("结束问题", Status("completed")),
                    ]);
                    if v.docs.len() > 1 {
                        for (i, clue) in v.docs.iter().enumerate() {
                            ops.push((field(clue, "locator"), Compare(i)));
                        }
                    }
                }
                ops.extend([("新问题", Form(Input::New)), ("观察目录", Scopes)]);
            }
            Page::Palace => {
                if matches!(field(self.current(), "kind"), "idea" | "note") {
                    ops.push(("转为研究问题", Form(Input::Promote)))
                }
                if !self.id().is_empty() {
                    ops.extend([
                        (
                            if v.recall.mentions.is_some() {
                                "返回关系"
                            } else {
                                "提到这里"
                            },
                            Mentions,
                        ),
                        (
                            "添加关系",
                            if v.recall.mentions.is_some() {
                                LinkMention
                            } else {
                                Form(Input::Seek)
                            },
                        ),
                        ("筛选关系", Relations),
                        ("查看原文", Inspect),
                        (
                            if v.recall.suggested {
                                "隐藏建议"
                            } else {
                                "显示建议"
                            },
                            Inferred,
                        ),
                    ]);
                    if !v.docs.is_empty() && v.recall.mentions.is_none() {
                        ops.push(("撤回关系", Remove));
                    }
                    if v.docs.len() > 8 {
                        ops.push((
                            if v.recall.expanded {
                                "收起邻居"
                            } else {
                                "展开全部邻居"
                            },
                            Expand,
                        ));
                    }
                }
                ops.push(("新问题", Form(Input::New)));
            }
            Page::Timeline => {
                ops.extend([
                    ("事件时间", Time(0)),
                    ("录入时间", Time(1)),
                    ("工作记录", Time(2)),
                    ("按年", Zoom(0)),
                    ("按月", Zoom(1)),
                    ("按日", Zoom(2)),
                    ("年鉴", Annual),
                    ("查看档案", Inspect),
                ]);
            }
            _ => (),
        }
        ops.into_iter()
            .map(|(s, op)| (s.to_owned(), Action::Recall(op)))
            .collect()
    }

    pub(in crate::ui::acropolis) fn recall_input(
        &mut self,
        input: Input,
        value: &str,
    ) -> Result<()> {
        let id = self.id().to_owned();
        let db = self.old.db;
        match input {
            Input::Attempt => {
                ensure!(self.pending["question"] == id, "所选问题已改变");
                mem::attempt(db, &id, value, field(&self.pending, "clue"))?;
                self.view.recall.history = true;
                self.view.side = 0;
                self.old.message = "已追加尝试".into();
                self.refresh()?;
            }
            Input::New | Input::Promote => {
                let key = mem::promote(db, if input == Input::Promote { &id } else { "" }, value)?;
                self.recall_page(Page::Research, Some(&key))?;
            }
            Input::Seek => {
                let mut targets = ws::find(db, value, false)?;
                targets.retain(|r| r["id"] != id && !field(r, "id").contains(':'));
                ensure!(!targets.is_empty(), "没有匹配的其他节点");
                let options = targets
                    .iter()
                    .enumerate()
                    .map(|(i, x)| {
                        (
                            format!("{}   {}", label(self.old.look, field(x, "kind")), title(x)),
                            Action::Recall(Destination(i)),
                        )
                    })
                    .collect();
                self.pending = json!(targets);
                self.menu("选择节点", options);
            }
            Input::Verb => {
                let quote = if self.pending["mention"].is_string() {
                    field(&self.pending, "basis").to_string()
                } else {
                    String::new()
                };
                let (verb, basis) = value.split_once('/').unwrap_or((value, &quote));
                ensure!(!verb.trim().is_empty(), "请写下关系");
                self.pending["verb"] = json!(verb.trim());
                self.pending["basis"] = json!(basis.trim());
                let desc = format!(
                    "{}  →  {}  →  {}",
                    title(self.current()),
                    verb.trim(),
                    title(&self.pending)
                );
                self.confirm(
                    "添加关系",
                    vec![desc, basis.trim().into()],
                    Action::Recall(Link),
                );
            }
            _ => {
                mem::configure(db, &id, input.field(), value)?;
                self.refresh()?;
                self.old.message = "已保存".into();
            }
        }
        Ok(())
    }
    pub(in crate::ui::acropolis) fn recall_op(&mut self, op: Op) -> Result<()> {
        let db = self.old.db;
        let id = self.id().to_owned();
        let v = &self.view;
        match op {
            More => self.menu(v.page.name(self.old.look), self.recall_menu()),
            Form(input) => {
                if input == Input::Attempt {
                    ensure!(!id.is_empty(), "请先选择问题");
                    let key = if !field(self.current(), "draft").is_empty() {
                        field(self.current(), "draft_clue")
                    } else {
                        field(self.clue(), "id")
                    };
                    self.pending = json!({"question":id,"clue":key});
                }
                self.form(Prompt::Recall(input));
            }
            Status(next) => {
                mem::change_status(db, &id, field(self.current(), "status"), next)?;
                self.refresh()?;
            }
            History => {
                self.view.recall.history = !v.recall.history;
                self.view.scroll = 0;
                if self.view.recall.history && self.size.width < 96 {
                    self.view.zone = Zone::Side;
                }
            }
            Compare(i) => {
                self.view.recall.chosen = field(&v.docs[i], "id").into();
                self.view.recall.history = false;
            }
            Source => {
                let item = self.clue();
                let file_id = field(item, "file_id");
                ensure!(!file_id.is_empty(), "没有来源");
                let mut r = crate::materials::inspect(
                    db,
                    &json!({"id":file_id,"kind":"file","title":item["locator"],"path":item["path"]}),
                )?;
                r["locator"] = item["locator"].clone();
                r["evidence_hit"] = item["excerpt"].clone();
                self.switch(View::new(Page::Detail, vec![r]));
            }
            Ignore | Later => {
                mem::respond(db, &id, field(self.clue(), "id"), op == Later)?;
                self.view.side = 0;
                self.refresh()?;
            }
            Scopes => {
                let roots = mem::evidence_scope(db)?;
                ensure!(!roots.is_empty(), "请先登记可读取正文的目录");
                let options = roots
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        (
                            format!(
                                "{}  {}",
                                if r["enabled"] == 1 {
                                    "已开启"
                                } else {
                                    "未开启"
                                },
                                field(r, "path")
                            ),
                            Action::Recall(Scope(i)),
                        )
                    })
                    .collect();
                self.pending = json!(roots);
                self.menu("观察目录", options);
            }
            Scope(i) => {
                let root = self.pending[i].clone();
                let enabled = root["enabled"] == 1;
                let action = if enabled {
                    "停止观察"
                } else {
                    "允许观察"
                };
                let effect = if enabled {
                    "停止后台检查。保留已有索引。"
                } else {
                    "打开工作区时检查变动，读取可索引正文并生成建议。"
                };
                let lines = vec![
                    field(&root, "path").to_owned(),
                    effect.into(),
                    "原件改动 0".into(),
                ];
                self.pending = root;
                self.confirm(action, lines, Action::Recall(TrustSource));
            }
            TrustSource => {
                mem::toggle_scope(db, &self.pending)?;
                self.observer = None;
                self.observer = mem::Background::start(db, self.old.name)?;
                self.old.message = "目录设置已保存".into();
            }
            Rescan => {
                let count = mem::refresh(db, &id)?;
                self.refresh()?;
                self.old.message = format!("已核对  {count}");
            }
            Inspect => {
                ensure!(
                    !id.is_empty()
                        && !id.starts_with("batch:")
                        && self.current()["kind"] != "missing",
                    "没有可用档案"
                );
                self.detail(&id)?;
            }
            Destination(i) => {
                self.pending = self.pending[i].take();
                self.form(Prompt::Recall(Input::Verb));
            }
            Mentions => {
                if id.is_empty() {
                    return Ok(());
                }
                let current = v.side;
                let next = if let Some(pos) = self.view.recall.mentions.take() {
                    pos
                } else {
                    self.view.recall.mentions = Some(current);
                    0
                };
                self.view.side = next;
                self.view.scroll = 0;
                self.view.zone = Zone::Main;
                self.recall_detail()?;
            }
            LinkMention => {
                let hit = v
                    .docs
                    .get(v.side)
                    .filter(|d| d["mention"].is_string())
                    .context("没有提及")?;
                self.pending = hit.clone();
                self.pending["quote"] = hit["basis"].clone();
                self.form(Prompt::Recall(Input::Verb));
            }
            Link => {
                if self.pending["mention"].is_string() {
                    ensure!(
                        mem::mentions(db, &id)?
                            .iter()
                            .any(|d| d["id"] == self.pending["id"]
                                && d["mention"] == self.pending["mention"]
                                && d["basis"] == self.pending["quote"]),
                        "提及已变化"
                    );
                }
                mem::add_link(
                    db,
                    &id,
                    field(&self.pending, "id"),
                    field(&self.pending, "verb"),
                    field(&self.pending, "basis"),
                )?;
                self.view.recall.mentions = None;
                self.view.recall.relation.clear();
                self.refresh()?;
                self.view.side = 0;
            }
            Remove => {
                let edge = v.docs.get(v.side).context("请选择关系")?.clone();
                let lines = vec![
                    title(self.current()).into(),
                    field(&edge, "relation").into(),
                    title(&edge).into(),
                    field(&edge, "basis").into(),
                ];
                self.pending = edge;
                self.confirm("撤回关系", lines, Action::Recall(ConfirmRemove));
            }
            ConfirmRemove => {
                mem::remove_link(db, &id, &self.pending)?;
                self.refresh()?;
            }
            Inferred => {
                self.view.recall.suggested = !v.recall.suggested;
                self.view.recall.mentions = None;
                self.refresh()?;
            }
            Relations => {
                let edges = mem::adjacent(db, &id, v.recall.suggested, "")?;
                let mut kinds = vec![String::new()];
                for r in &edges {
                    let rel = field(r, "relation").to_owned();
                    if !kinds.contains(&rel) {
                        kinds.push(rel);
                    }
                }
                let options = kinds
                    .iter()
                    .enumerate()
                    .map(|(i, k)| {
                        (
                            if i == 0 { "全部".into() } else { k.clone() },
                            Action::Recall(Filter(i)),
                        )
                    })
                    .collect();
                self.pending = json!(kinds);
                self.menu("关系", options);
            }
            Filter(i) => {
                self.view.recall.mentions = None;
                self.view.recall.relation = self.pending[i].as_str().unwrap_or_default().into();
                self.view.side = 0;
                self.refresh()?;
            }
            Expand => {
                self.view.recall.expanded = !v.recall.expanded;
                if !self.view.recall.expanded {
                    self.view.side = self.view.side.min(7)
                }
            }
            Center(i) => {
                let edge = v.docs.get(i).context("请选择邻居")?;
                let next = field(edge, "id").to_owned();
                self.recall_page(Page::Palace, Some(&next))?;
                ws::remember(db, &next, "palace", "", "OPEN")?;
            }
            Time(mode) => {
                let mut next = View::new(Page::Timeline, vec![]);
                next.recall.mode = mode;
                next.recall.zoom = v.recall.zoom;
                next.query = v.query.clone();
                Self::memory_rows(db, &mut next, &id, "")?;
                self.switch(next);
                self.recall_detail()?;
            }
            Zoom(zoom) => {
                self.view.recall.zoom = zoom;
                time_index(&mut self.view);
            }
            Annual => {
                let year = field(self.current(), "date_value")
                    .get(..4)
                    .context("此项年份未知")?
                    .to_owned();
                let mut next = View::new(Page::Timeline, vec![]);
                next.recall.year = year;
                Self::memory_rows(db, &mut next, &id, "")?;
                self.switch(next);
                self.recall_detail()?;
            }
        }
        Ok(())
    }
}
