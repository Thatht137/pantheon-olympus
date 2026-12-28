use super::{layout::*, *};
use crate::materials as mat;
use std::collections::BTreeSet;

mod commands;
mod screens;

#[derive(Default)]
pub(super) struct Shelf {
    pub mode: usize,
    pub root: String,
    pub folder: String,
    pub filter: String,
    pub marks: BTreeSet<usize>,
    pub split: bool,
    pub expanded: bool,
    pub history: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Op {
    Mode(usize),
    Locations,
    Choose(usize),
    CopyPath,
    Link,
    Target(usize),
    ConfirmLink,
    Extract,
    Text,
    ClearText,
    Present,
    Feature,
    Collect,
    Summary,
    Materials,
    Export,
    Write,
    Project,
    Preview,
    Apply,
    Decide(i64),
    History,
    Reverse,
    Undo,
    Toggle(usize),
    Split,
    Access,
    See(usize),
    LinkExisting,
    Separate,
    More,
    Reopen,
    LocatePath,
    AcceptPath,
}

pub(super) fn local(page: Page) -> bool {
    matches!(page, Page::Library | Page::Museum | Page::Review)
}

pub(super) fn preview(l: Look, file: &Value) -> &str {
    let text = field(file, "snippet");
    if !text.is_empty() {
        return text;
    }
    match field(file, "extraction_state") {
        "unsupported" | "unavailable" | "missing_extractor" => l.t("缺少提取器", "No extractor"),
        "denied" | "restricted" => l.t("未授权读取正文", "Text unavailable"),
        _ => l.t("仅文件名", "Name only"),
    }
}

fn title(v: &Value) -> &str {
    field(v, "title")
}
fn items(v: &Value) -> &[Value] {
    array(v, "fields")
}

impl Deck<'_> {
    pub(super) fn archive_page(&mut self, page: Page, selected: Option<&str>) -> Result<()> {
        let mut v = View::new(page, vec![]);
        let db = self.old.db;
        match page {
            Page::Library => {
                if let Some(id) = selected {
                    let r = catalog::get_record(db, id)?;
                    v.shelf.mode = 3;
                    v.shelf.root = field(&r, "kind").into();
                }
                Self::load_library(db, &mut v)?;
            }
            Page::Museum => Self::load_wall(db, &mut v)?,
            Page::Review => Self::load_queue(db, &mut v)?,
            _ => return Ok(()),
        }
        if let Some(id) = selected {
            if !v.rows.iter().any(|r| r["id"] == id) {
                self.old.message = self
                    .old
                    .look
                    .t("该视角没有此记录", "Unavailable for this record")
                    .into();
                return Ok(());
            }
            v.keep(id);
        }
        self.switch(v);
        self.archive_detail()
    }
    fn load_library(db: &rusqlite::Connection, v: &mut View) -> Result<()> {
        v.docs = mat::branches(db, v.shelf.mode)?;
        if let Some(i) = v.docs.iter().position(|r| r["id"] == v.shelf.root) {
            v.side = i
        } else {
            v.side = 0;
            v.shelf.root = v
                .docs
                .first()
                .map(|r| field(r, "id").into())
                .unwrap_or_default();
            v.shelf.folder.clear();
        }
        if v.shelf.folder.is_empty() {
            v.shelf.folder = v.shelf.root.clone();
        }
        v.rows = mat::children(db, v.shelf.mode, &v.shelf.root, &v.shelf.folder, &v.query)?;
        Ok(())
    }

    pub(super) fn filter_branch(&mut self, query: &str) -> Result<()> {
        if query.is_empty() {
            if self.view.query.is_empty() {
                return Ok(());
            }
            return self.back();
        }
        let mut v = View::new(Page::Library, vec![]);
        v.shelf.root = self.view.shelf.root.clone();
        v.shelf.folder = self.view.shelf.folder.clone();
        v.query = query.to_owned();
        Self::load_library(self.old.db, &mut v)?;
        v.pos = v.rows.iter().position(|r| r["kind"] == "file").unwrap_or(0);
        if self.view.query.is_empty() {
            self.switch(v)
        } else {
            self.view = v;
        }
        self.archive_detail()
    }

    fn load_wall(db: &rusqlite::Connection, v: &mut View) -> Result<()> {
        let mut result = mat::exhibits(db, &v.query)?;
        let mut years = BTreeSet::new();
        let mut tags = BTreeSet::new();
        for row in &result {
            let year = field(row, "date_value").get(..4).unwrap_or("日期未知");
            years.insert(year.to_owned());
            tags.extend(field(row, "tags").split_whitespace().map(str::to_owned));
        }
        let mut cols = vec![
            json!({"id":"","title":"全部"}),
            json!({"id":"basket","title":"材料清单"}),
        ];
        for y in years.into_iter().rev() {
            cols.push(json!({"id":format!("year:{y}"),"title":y}));
        }
        for t in tags {
            cols.push(json!({"id":format!("tag:{t}"),"title":format!("#{t}")}));
        }
        let key = &v.shelf.filter;
        v.side = cols.iter().position(|i| i["id"] == *key).unwrap_or(0);
        result.retain(|r| match key.as_str() {
            "" => true,
            "basket" => r["collected"] == 1,
            "year:日期未知" => field(r, "date_value").is_empty(),
            k if k.starts_with("year:") => field(r, "date_value").starts_with(&k[5..]),
            k => field(r, "tags").split_whitespace().any(|t| t == &k[4..]),
        });
        v.docs = cols;
        v.rows = result;
        Ok(())
    }
    fn load_queue(db: &rusqlite::Connection, v: &mut View) -> Result<()> {
        let mut data = mat::queue(db, v.shelf.history)?;
        if v.shelf.history {
            data.retain(|r| matches!(field(r, "state"), "deferred" | "undone" | "ignored"));
        }
        if !v.query.is_empty() {
            let needle = v.query.to_lowercase();
            data.retain(|r| r.to_string().to_lowercase().contains(&needle));
        }
        v.rows = data;
        Ok(())
    }
    pub(super) fn reload_archive(&mut self) -> Result<()> {
        let db = self.old.db;
        let id = self.id().to_owned();
        let path = field(self.current(), "path").to_owned();
        let v = &mut self.view;
        match v.page {
            Page::Library => Self::load_library(db, v)?,
            Page::Museum => Self::load_wall(db, v)?,
            Page::Review => Self::load_queue(db, v)?,
            _ => return Ok(()),
        }
        v.keep(&id);
        if !path.is_empty() {
            if let Some(i) = v
                .rows
                .iter()
                .position(|r| r["path"] == path && r["id"] == id)
            {
                v.pos = i;
            }
        }
        if v.rows.is_empty() {
            v.shelf.expanded = false;
        }
        self.archive_detail()
    }

    pub(super) fn archive_detail(&mut self) -> Result<()> {
        let db = self.old.db;
        let id = self.id();
        let r = self.current();
        let mut d = if id.is_empty() {
            Value::Null
        } else if r["case"] == 1 {
            let old = &self.view.detail;
            let target = (old["id"] == id && old["initial_subject"] == r["subject"])
                .then(|| field(old, "subject"));
            mat::check(db, id, target)?
        } else if r["suggestion"] == 1 {
            catalog::drafts::review(db, id)?
        } else if r["file_id"].is_string() && self.view.page == Page::Review {
            let mut file = r.clone();
            file["id"] = r["file_id"].clone();
            mat::inspect(db, &file)?
        } else if id.starts_with("grant:") {
            r.clone()
        } else {
            mat::inspect(db, r)?
        };
        if self.view.page == Page::Museum && !id.is_empty() {
            d["summary_verified"] = json!(mat::summary(db, id).unwrap_or_default());
        }
        let same = self.view.detail == d;
        if self.view.page == Page::Review && !same {
            self.view.side = 0;
            self.view.shelf.marks.clear();
            self.view.shelf.split = false;
        }
        if !same {
            self.view.scroll = 0;
        }
        self.view.detail = d;
        Ok(())
    }
    pub(super) fn archive_enter(&mut self) -> Result<()> {
        let id = self.id().to_owned();
        let v = &self.view;
        if v.zone == Zone::Nav {
            if v.page == Page::Review {
                self.view.zone = Zone::Main;
                return Ok(());
            }
            let Some(entry) = v.docs.get(v.side) else {
                return Ok(());
            };
            let key = field(entry, "id").to_owned();
            match v.page {
                Page::Library => {
                    let mut next = View::new(Page::Library, vec![]);
                    next.shelf.root = key;
                    next.shelf.mode = v.shelf.mode;
                    Self::load_library(self.old.db, &mut next)?;
                    self.switch(next);
                }
                Page::Museum => {
                    let mut next = View::new(Page::Museum, vec![]);
                    next.shelf.filter = key;
                    next.query = v.query.clone();
                    Self::load_wall(self.old.db, &mut next)?;
                    next.keep(&id);
                    self.switch(next);
                }
                _ => {}
            }
            return self.archive_detail();
        }
        if id.is_empty() {
            return self.archive_op(Op::More);
        }
        if v.page == Page::Library && self.current()["kind"] == "directory" {
            let mut next = View::new(Page::Library, vec![]);
            next.shelf.root = v.shelf.root.clone();
            next.shelf.folder = field(self.current(), "path").into();
            Self::load_library(self.old.db, &mut next)?;
            self.switch(next);
            return self.archive_detail();
        }
        match v.page {
            Page::Museum if !v.shelf.expanded => self.archive_op(Op::Present),
            Page::Review if self.current()["case"] == 1 && !v.shelf.marks.is_empty() => {
                self.archive_op(Op::Preview)
            }
            Page::Review if self.current()["suggestion"] == 1 => self.bridge(Command::Handoff),
            Page::Review if id.starts_with("grant:") => self.old.command(Command::Handoff),
            Page::Library if self.current()["kind"] != "file" => self.detail(&id),
            Page::Library if v.zone != Zone::Side => {
                self.view.zone = Zone::Side;
                if !id.starts_with("item:") {
                    ws::remember(
                        self.old.db,
                        &id,
                        "file",
                        field(self.current(), "path"),
                        "OPEN",
                    )?
                }
                Ok(())
            }
            _ => self.archive_op(Op::More),
        }
    }
    pub(super) fn archive_select(&mut self, z: Zone, i: usize) -> Result<()> {
        let v = &mut self.view;
        match (v.page, z) {
            (_, Zone::Side) => v.scroll = i,
            (Page::Review, Zone::Main) | (Page::Library | Page::Museum, Zone::Nav) => v.side = i,
            _ if i != v.pos => {
                v.pos = i;
                self.archive_detail()?;
            }
            _ => (),
        }
        Ok(())
    }
    pub(super) fn archive_key(&mut self, key: Key) -> Result<bool> {
        use Op::*;
        let v = &self.view;
        if !local(v.page) {
            return Ok(false);
        }
        let action = match key {
            Key::Esc if v.shelf.expanded => {
                self.view.shelf.expanded = false;
                self.view.zone = Zone::Main;
                return Ok(true);
            }
            Key::Esc if v.zone == Zone::Side => {
                self.view.zone = Zone::Main;
                return Ok(true);
            }
            Key::Esc if v.page == Page::Library && v.shelf.mode == 0 && !v.query.is_empty() => {
                self.back()?;
                return Ok(true);
            }
            Key::Char(' ') if v.page == Page::Review && v.zone == Zone::Main => Toggle(v.side),
            Key::Char('b') if v.page == Page::Museum => Feature,
            Key::Char('d') if v.page == Page::Museum => Collect,
            Key::Char('y') if v.page == Page::Museum => Summary,
            Key::Char('y') if v.page == Page::Library => CopyPath,
            Key::Char('w') if v.page == Page::Museum => Materials,
            Key::Char('[' | ']') if v.page == Page::Library => {
                Mode((v.shelf.mode + if key == Key::Char('[') { 3 } else { 1 }) % 4)
            }
            Key::Char('g') if v.page == Page::Review => More,
            Key::Char('l') if v.page == Page::Library && self.current()["kind"] == "file" => Link,
            Key::Char('h') if v.page == Page::Review => History,
            Key::Char('z') if v.page == Page::Review || v.page == Page::Museum => Reverse,
            Key::Char('o' | 'O') if v.page == Page::Review || v.page == Page::Museum => Locations,
            Key::Char('f') if v.page == Page::Library || v.page == Page::Museum => Locations,
            Key::Left | Key::Right if v.page == Page::Museum && v.zone == Zone::Main => {
                self.move_by(Zone::Main, if key == Key::Left { -1 } else { 1 })?;
                return Ok(true);
            }
            _ => return Ok(false),
        };
        self.archive_op(action)?;
        Ok(true)
    }
}
