use super::{layout::*, *};
use crate::memory as mem;
mod actions;
mod screens;

#[derive(Default, Clone)]
pub(super) struct State {
    mode: usize,
    zoom: usize,
    year: String,
    batch: String,
    chosen: String,
    trail: Vec<(String, String)>,
    relation: String,
    suggested: bool,
    mentions: Option<usize>,
    expanded: bool,
    history: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Input {
    New,
    Promote,
    Blocker,
    Required,
    Date,
    Next,
    Attempt,
    Seek,
    Verb,
}
impl Input {
    pub(super) fn title(self, l: Look) -> &'static str {
        match self {
            Self::New | Self::Promote => l.t("研究问题", "Question"),
            Self::Blocker => l.t("受阻原因", "Obstacle"),
            Self::Required => l.t("尚缺条件", "Requirements"),
            Self::Date => l.t("复查日期   YYYY-MM-DD", "Revisit   YYYY-MM-DD"),
            Self::Next => l.t("下一步", "Next"),
            Self::Attempt => l.t("新尝试", "New attempt"),
            Self::Seek => l.t("查找节点", "Find node"),
            Self::Verb => l.t("关系   动词 / 依据", "Verb / Evidence"),
        }
    }
    fn field(self) -> &'static str {
        match self {
            Self::Date => "revisit_on",
            Self::Blocker => "blocker",
            Self::Required => "required",
            Self::Next => "next_step",
            Self::Attempt => "draft",
            Self::Promote => "title",
            _ => "",
        }
    }
    pub(super) fn original(self, r: &Value) -> &str {
        field(r, self.field())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Op {
    Form(Input),
    More,
    Status(&'static str),
    History,
    Compare(usize),
    Source,
    Later,
    Ignore,
    Rescan,
    Scopes,
    Scope(usize),
    TrustSource,
    Inspect,
    Destination(usize),
    Link,
    Remove,
    ConfirmRemove,
    Inferred,
    Mentions,
    LinkMention,
    Relations,
    Filter(usize),
    Expand,
    Center(usize),
    Time(usize),
    Zoom(usize),
    Annual,
}
pub(super) fn local(p: Page) -> bool {
    matches!(p, Page::Research | Page::Palace | Page::Timeline)
}
fn title(r: &Value) -> &str {
    field(r, "title")
}
fn text<'a>(r: &'a Value, k: &str, missing: &'a str) -> &'a str {
    match field(r, k) {
        "" => missing,
        x => x,
    }
}
fn bucket(v: &View, row: &Value) -> String {
    if !v.recall.year.is_empty() {
        return field(row, "section").to_owned();
    }
    if !v.recall.batch.is_empty() {
        return v.recall.batch.clone();
    }
    let date = field(row, "date_value");
    if date.is_empty() {
        return "日期未知".into();
    }
    let max = [4, 7, 10][v.recall.zoom];
    if let Some(text) = date.get(..max) {
        return text.into();
    }
    if date.len() == 4 {
        format!("{date} 月份未知")
    } else {
        format!("{date} 日期未知")
    }
}

fn time_index(v: &mut View) {
    let mut prev = String::new();
    v.docs.clear();
    for (i, row) in v.rows.iter().enumerate() {
        let key = bucket(v, row);
        if key != prev {
            v.docs.push(json!({"title":key,"start":i}));
            prev = key;
        }
    }
    v.side = v
        .docs
        .iter()
        .rposition(|r| r["start"].as_u64().unwrap_or_default() <= v.pos as u64)
        .unwrap_or(0);
}

impl Deck<'_> {
    pub(super) fn recall_page(&mut self, page: Page, selected: Option<&str>) -> Result<()> {
        let mut next = View::new(page, vec![]);
        let id = selected.unwrap_or("");
        let db = self.old.db;
        if page == Page::Palace && self.view.page == page && !id.is_empty() {
            next.recall.trail = self.view.recall.trail.clone();
            if let Some(i) = next.recall.trail.iter().position(|(k, _)| k == id) {
                next.recall.trail.truncate(i);
            } else {
                next.recall
                    .trail
                    .push((self.id().to_owned(), title(self.current()).into()));
            }
            next.recall.suggested = self.view.recall.suggested;
        }
        Self::memory_rows(db, &mut next, id, "")?;
        if !id.is_empty() && !next.rows.iter().any(|r| r["id"] == id) {
            self.old.message = self.old.look.t("此项没有该视角", "No such view").into();
            return Ok(());
        }
        if next.page == Page::Research && !id.is_empty() && !next.rows.is_empty() {
            ws::remember(
                db,
                field(&next.rows[next.pos], "id"),
                "research",
                "",
                "OPEN",
            )?;
        }
        self.switch(next);
        self.recall_detail()
    }
    fn memory_rows(db: &rusqlite::Connection, v: &mut View, id: &str, uid: &str) -> Result<()> {
        let view = &v.recall;
        v.rows = match v.page {
            Page::Palace => mem::ideas(db, &v.query, if v.query.is_empty() { id } else { "" })?,
            Page::Research => mem::questions(db, &v.query)?,
            Page::Timeline if !view.batch.is_empty() => mem::imports(db, &view.batch)?,
            Page::Timeline if !view.year.is_empty() => mem::annual(db, &view.year)?,
            Page::Timeline => mem::timeline(db, view.mode, &v.query)?,
            _ => vec![],
        };
        v.keep(id);
        if !uid.is_empty() {
            if let Some(i) = v.rows.iter().position(|r| r["uid"] == uid) {
                v.pos = i;
            }
        }
        if v.page == Page::Timeline {
            time_index(v);
        }
        Ok(())
    }
    pub(super) fn reload_recall(&mut self) -> Result<()> {
        let id = self.id().to_owned();
        let uid = field(self.current(), "uid").to_owned();
        let old = self.view.side;
        let edge = self.view.docs.get(old).cloned().unwrap_or_default();
        Self::memory_rows(self.old.db, &mut self.view, &id, &uid)?;
        self.recall_detail()?;
        if self.view.page == Page::Palace {
            self.view.side = self.view.docs.iter().position(|r| r == &edge).unwrap_or(0);
        }
        Ok(())
    }
    fn recall_detail(&mut self) -> Result<()> {
        let db = self.old.db;
        let key = self.id().to_owned();
        let id = key.as_str();
        let v = &mut self.view;
        if id.is_empty() {
            v.detail = Value::Null;
            v.docs.clear();
            return Ok(());
        }
        match v.page {
            Page::Research => {
                v.detail = mem::story(db, id)?;
                v.docs = array(&v.detail, "clues").to_vec();
                let pick = &v.recall.chosen;
                if !v.docs.iter().any(|r| r["id"] == *pick) {
                    v.recall.chosen = v
                        .docs
                        .first()
                        .map(|r| field(r, "id").to_owned())
                        .unwrap_or_default();
                }
            }
            Page::Palace => {
                v.detail = catalog::get_record(db, id)?;
                v.docs = if v.recall.mentions.is_some() {
                    mem::mentions(db, id)?
                } else {
                    mem::adjacent(db, id, v.recall.suggested, &v.recall.relation)?
                };
                v.side = v.side.min(v.docs.len().saturating_sub(1));
            }
            Page::Timeline => {
                v.detail = if id.starts_with("batch:") || v.rows[v.pos]["kind"] == "missing" {
                    v.rows[v.pos].clone()
                } else {
                    catalog::get_record(db, id)?
                };
                v.side = v
                    .docs
                    .iter()
                    .rposition(|r| r["start"].as_u64().unwrap_or_default() <= v.pos as u64)
                    .unwrap_or(0);
            }
            _ => {}
        }
        Ok(())
    }

    fn clue(&self) -> &Value {
        self.view
            .docs
            .iter()
            .find(|r| r["id"] == self.view.recall.chosen)
            .unwrap_or(&Value::Null)
    }
    pub(super) fn recall_select(&mut self, z: Zone, i: usize) -> Result<()> {
        let v = &mut self.view;
        if z == Zone::Side {
            v.scroll = i;
            return Ok(());
        }
        match (v.page, z) {
            (Page::Timeline, Zone::Nav) => {
                if let Some(r) = v.docs.get(i) {
                    v.pos = r["start"].as_u64().unwrap_or_default() as usize;
                    v.scroll = 0;
                    self.recall_detail()?;
                }
            }
            (Page::Palace | Page::Research, Zone::Main) => {
                v.side = i;
                if i >= 8 {
                    v.recall.expanded = true;
                }
                v.scroll = 0;
            }
            _ if v.pos != i && i < v.rows.len() => {
                v.pos = i;
                v.scroll = 0;
                v.side = 0;
                v.recall.chosen.clear();
                v.recall.expanded = false;
                self.recall_detail()?;
            }
            _ => (),
        }
        Ok(())
    }
    pub(super) fn recall_enter(&mut self) -> Result<()> {
        let v = &self.view;
        if v.zone == Zone::Nav {
            if v.page == Page::Research {
                ws::remember(self.old.db, self.id(), "research", "", "OPEN")?;
            }
            self.view.zone = Zone::Main;
            return Ok(());
        }
        if v.zone == Zone::Side && v.page == Page::Research && !self.clue().is_null() {
            return self.recall_op(Op::Source);
        }
        if self.id().is_empty() {
            return self.recall_op(if v.page == Page::Research {
                Op::Form(Input::New)
            } else {
                Op::More
            });
        }
        match v.page {
            Page::Palace if !v.docs.is_empty() => self.recall_op(Op::Center(v.side)),
            Page::Palace => self.recall_op(Op::More),
            Page::Research => {
                let actions = self.study_actions();
                self.recall_op(actions.get(v.side).map(|c| c.1).unwrap_or(Op::More))
            }
            _ if self.current()["kind"] == "import" => {
                let mut next = View::new(Page::Timeline, vec![]);
                next.recall.batch = field(self.current(), "date_value").to_owned();
                Self::memory_rows(self.old.db, &mut next, "", "")?;
                self.switch(next);
                self.recall_detail()
            }
            _ => self.recall_op(Op::Inspect),
        }
    }
    pub(super) fn recall_key(&mut self, k: Key) -> Result<bool> {
        use Op::*;
        let page = self.view.page;
        if !local(page) {
            return Ok(false);
        }
        let op = match (page, k) {
            (_, Key::Esc) if self.view.zone == Zone::Side => {
                self.view.zone = Zone::Main;
                return Ok(true);
            }
            (_, Key::Char('g')) => More,
            (_, Key::Char('f')) if page == Page::Research && !self.clue().is_null() => Source,
            (Page::Research, Key::Char('b')) => Form(Input::Attempt),
            (Page::Research, Key::Char('h')) => History,
            (Page::Research, Key::Char('.')) => Form(Input::Next),
            (Page::Palace, Key::Char('b')) => Form(Input::Promote),
            (Page::Palace, Key::Char('w')) => Mentions,
            (Page::Palace, Key::Esc) if self.view.recall.mentions.is_some() => Mentions,
            (Page::Palace, Key::Char('l')) if self.view.recall.mentions.is_some() => LinkMention,
            (Page::Palace, Key::Char('l')) => Form(Input::Seek),
            (Page::Palace, Key::Char('d')) => Inferred,
            (Page::Palace, Key::Char(']')) => Expand,
            (Page::Timeline, Key::Char('y')) => Annual,
            (Page::Timeline, Key::Char('[' | ']')) => {
                Zoom((self.view.recall.zoom + if k == Key::Char('[') { 2 } else { 1 }) % 3)
            }
            (Page::Timeline, Key::Char('w')) => Time((self.view.recall.mode + 1) % 3),
            _ => return Ok(false),
        };
        self.recall_op(op)?;
        Ok(true)
    }
}
