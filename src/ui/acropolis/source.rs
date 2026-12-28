use super::*;
use crate::workspace::excerpt::{self, Excerpt};
use layout::{cell, line, part};
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Default)]
pub(super) struct Reader {
    pub body: String,
    pub lines: Vec<String>,
    pub width: u16,
}

#[derive(Default)]
pub(super) struct Preview {
    pub data: Excerpt,
    pub index: usize,
    pub positioned: bool,
    pub from: Option<Zone>,
    waiting: Option<Receiver<Result<Excerpt>>>,
}

pub(super) struct Request {
    row: Value,
    query: Option<String>,
    deliver: Sender<Result<Excerpt>>,
}

impl Preview {
    pub fn poll(&mut self) -> Result<bool> {
        let Some(rx) = &self.waiting else {
            return Ok(false);
        };
        let result = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Ok(result) => result,
            Err(_) => Err(anyhow::anyhow!("预览中断")),
        };
        self.waiting = None;
        self.data = result?;
        Ok(true)
    }
}

fn worker(name: String) -> Sender<Request> {
    let (tx, rx) = mpsc::channel::<Request>();
    thread::spawn(move || {
        let mut conn = None;
        while let Ok(first) = rx.recv() {
            // 快速移动时只取最后一次请求。每个选择独占回传通道。
            let req = rx.try_iter().last().unwrap_or(first);
            let result = (|| {
                if conn.is_none() {
                    conn = Some(db::open(&name, false)?)
                }
                excerpt::fetch(conn.as_ref().unwrap(), &req.row, req.query.as_deref())
            })();
            let _ = req.deliver.send(result);
        }
    });
    tx
}

impl Deck<'_> {
    pub(super) fn fetch_source(&mut self) -> Result<()> {
        self.view.preview = Preview::default();
        let project = self.view.page == Page::Projects;
        let row = if project {
            self.doc()
        } else {
            Some(self.current())
        };
        let Some(row) = row else { return Ok(()) };
        if row.is_null()
            || row["item_id"].is_number()
            || row["state"] == "missing"
            || row["suggestion"] == 1
        {
            return Ok(());
        }
        if !project && row["case"] != 1 && row["kind"] != "file" && !row["snippet"].is_string() {
            return Ok(());
        }
        let row = row.clone();
        let query = (!project).then(|| self.view.query.clone());
        if self.old.db.path().is_none_or(str::is_empty) {
            self.view.preview.data = excerpt::fetch(self.old.db, &row, query.as_deref())?;
        } else {
            let (deliver, waiting) = mpsc::channel();
            self.sources
                .get_or_insert_with(|| worker(self.old.name.to_owned()))
                .send(Request {
                    row,
                    query,
                    deliver,
                })
                .map_err(|_| anyhow::anyhow!("预览中断"))?;
            self.view.preview.waiting = Some(waiting);
        }
        Ok(())
    }

    pub(super) fn toggle_paths(&mut self) {
        let v = &mut self.view;
        if let Some(zone) = v.preview.from.take() {
            v.zone = zone;
            v.preview.index = 0;
        } else if !v.preview.data.paths.is_empty() || v.preview.waiting.is_some() {
            v.preview.from = Some(v.zone);
            v.zone = Zone::Side;
        }
        v.scroll = 0;
        v.preview.positioned = false;
    }

    pub(super) fn draw_paths(&mut self, f: &mut Frame, r: Rect) {
        let l = self.old.look;
        let p = &self.view.preview;
        let mut lines = Vec::new();
        let mut current = 0;
        for (i, file) in p.data.paths.iter().enumerate() {
            if i == p.index {
                current = lines.len()
            }
            for text in wrap(field(file, "path"), r.width) {
                lines.push((i, text))
            }
            lines.push((i, String::new()));
        }
        let start = current.min(lines.len().saturating_sub(r.height as usize));
        for (y, (i, text)) in lines
            .into_iter()
            .skip(start)
            .take(r.height as usize)
            .enumerate()
        {
            let on = i == self.view.preview.index && !text.is_empty();
            let style = if on { l.selected() } else { l.panel() };
            if on {
                line(f, r, y as u16, style)
            }
            cell(f, r, 0, y as u16, r.width, &text, style);
            self.hit(part(r, 0, y as u16, r.width, 1), Hit::Select(Zone::Side, i));
        }
    }

    pub(super) fn draw_excerpt(&mut self, f: &mut Frame, r: Rect) {
        let l = self.old.look;
        let data = &self.view.preview.data;
        let path = field(&data.paths[0], "path");
        let name = std::path::Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let head = if let Some(i) = data.hit {
            if l.en {
                format!("{name}   Line {}", i + 1)
            } else {
                format!("{name}   第 {} 行", i + 1)
            }
        } else {
            name.into_owned()
        };
        let mut lines = vec![(head, l.gold()), (String::new(), l.panel())];
        let mut mark = None;
        for (j, text) in data.lines.iter().enumerate() {
            let matched = Some(j + data.first) == data.hit;
            if matched {
                mark = Some(lines.len())
            }
            let style = if matched { l.selected() } else { l.panel() };
            for s in wrap(text, r.width) {
                lines.push((s, style))
            }
        }
        if data.paths.len() > 1 {
            lines.push((String::new(), l.panel()));
            for item in data.paths.iter().skip(1) {
                let path = field(item, "short_path");
                lines.push((path.to_string(), l.soft()));
            }
        }
        if !self.view.preview.positioned && self.view.scroll == 0 {
            if let Some(i) = mark.filter(|&i| i >= r.height.saturating_sub(1) as usize) {
                self.view.scroll = i.saturating_sub(2)
            }
            self.view.preview.positioned = true;
        }
        let top = self
            .view
            .scroll
            .min(lines.len().saturating_sub(r.height as usize));
        self.view.scroll = top;
        for (y, (s, style)) in lines.iter().skip(top).take(r.height as usize).enumerate() {
            if *style == l.selected() {
                line(f, r, y as u16, *style)
            }
            cell(f, r, 0, y as u16, r.width, s, *style)
        }
        self.hit(r, Hit::Select(Zone::Side, top));
    }
}
