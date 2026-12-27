use super::{
    action::{Command, Confirm, Input, Overlay},
    desk::Page,
    icons,
    work::{array, field, App},
    Look,
};
use crate::{db, files::extract, model, prometheus};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
};

pub(super) enum Request {
    Ocr(String, String, String),
    Model(model::Plan),
    Snapshot(PathBuf),
}

enum Reply {
    Ocr(Box<extract::Preview>),
    Model(Value),
    Snapshot(PathBuf, Value),
}

pub(super) struct Worker {
    handle: JoinHandle<Result<Reply>>,
    stop: Arc<AtomicBool>,
    label: &'static str,
}

impl Worker {
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn close(self) {
        self.cancel();
        let _ = self.handle.join();
    }
    pub fn label(&self, l: Look) -> &str {
        if self.stop.load(Ordering::Relaxed) {
            l.t("取消中", "Stopping")
        } else {
            self.label
        }
    }
}

impl App<'_> {
    pub fn work_on(&mut self, request: Request) -> Result<()> {
        ensure!(!self.demo() && !self.busy(), "当前不可执行");
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let name = self.name.to_owned();
        let l = self.look;
        let label = match &request {
            Request::Ocr(..) => l.t("识别中", "Reading"),
            Request::Model(_) => l.t("推理中", "Thinking"),
            Request::Snapshot(_) => l.t("读取快照", "Loading"),
        };
        let handle =
            thread::Builder::new()
                .name("olympus-local".into())
                .spawn(move || {
                    let conn = db::open(&name, false)?;
                    match request {
                        Request::Ocr(record, file, lang) => Ok(Reply::Ocr(Box::new(
                            extract::preview(&conn, &record, Some(&file), &lang, &cancel)?,
                        ))),
                        Request::Model(plan) => Ok(Reply::Model(plan.send(&conn, &cancel)?)),
                        Request::Snapshot(path) => {
                            let results = prometheus::browse(&conn, Some(&path), "")?;
                            Ok(Reply::Snapshot(path, results))
                        }
                    }
                })?;
        self.worker = Some(Worker {
            handle,
            stop,
            label,
        });
        Ok(())
    }

    pub fn finish_worker(&mut self) -> Result<()> {
        if !matches!(self.overlay, Overlay::None)
            || !self.worker.as_ref().is_some_and(|w| w.handle.is_finished())
        {
            return Ok(());
        }
        let worker = self.worker.take().unwrap();
        let l = self.look;
        let result = worker
            .handle
            .join()
            .map_err(|_| anyhow::anyhow!("本机任务中断"))?;
        if worker.stop.load(Ordering::Relaxed) {
            self.message = l.t("已取消", "Cancelled").into();
            return Ok(());
        }
        match result? {
            Reply::Ocr(preview) => {
                let p = preview.details();
                let mut lines = vec![
                    field(&p, "path").into(),
                    format!("{}   {}", field(&p, "engine"), field(&p, "language")),
                ];
                for (i, page) in field(&p, "body").split('\u{c}').enumerate() {
                    lines.push(String::new());
                    lines.push(format!("{}  {}", l.t("页", "Page"), i + 1));
                    lines.extend(page.lines().map(String::from));
                }
                self.sheet(
                    l.t("加入正文索引", "Index text"),
                    lines,
                    Some(Confirm::Ocr(preview)),
                    None,
                );
            }
            Reply::Model(result) => {
                let mut lines = vec![
                    format!("{}  {}", l.t("推断", "Inference"), field(&result, "model")),
                    result["inference"]
                        .as_str()
                        .unwrap_or(l.t("证据不足", "Insufficient evidence"))
                        .into(),
                ];
                let mut links = vec![];
                if !array(&result, "verified").is_empty() {
                    lines.extend([String::new(), l.t("已核实", "Verified").into()]);
                    for fact in array(&result, "verified") {
                        lines.push(format!(
                            "[{}]  {}  {}",
                            fact["source"],
                            field(fact, "field"),
                            field(fact, "value")
                        ));
                    }
                    let id = field(&result, "record_id");
                    let title = crate::catalog::get_record(self.db, id)?;
                    links.push((self.title(&title), Command::Jump(id.into())));
                }
                self.sheet(l.t("本机问答", "Local answer"), lines, None, None);
                if let Overlay::Sheet(sheet) = &mut self.overlay {
                    sheet.links = links;
                }
            }
            Reply::Snapshot(path, data) => {
                db::set_snapshot(self.db, Some(&path))?;
                let mut desk = super::desk::Desk::new(Page::Prometheus, false);
                desk.accept(Ok(data));
                self.desk = Some(desk);
            }
        }
        Ok(())
    }

    pub fn assist_command(&mut self, cmd: Command) -> Result<()> {
        let l = self.look;
        let id = self.id().to_owned();
        match cmd {
            Command::Text(clear) => {
                let mut items = vec![];
                let mut seen = std::collections::HashSet::new();
                for file in array(&self.record, "files") {
                    let key = field(file, "id");
                    if file["extraction_state"] != "indexed" || !seen.insert(key) {
                        continue;
                    }
                    let path = field(file, "path");
                    items.push((
                        format!("{}  {}", icons::PAGE, super::view::tail(path, 62)),
                        Command::Read(key.to_owned(), clear),
                    ));
                }
                ensure!(!items.is_empty(), "未找到匹配的索引正文");
                if items.len() == 1 {
                    return self.command(items.remove(0).1);
                }
                self.menu(l.t("索引正文", "Indexed text"), items, false, None);
            }
            Command::Read(file, clear) => {
                let doc = extract::indexed(self.db, &id, Some(&file))?;
                let path = array(&self.record, "files")
                    .iter()
                    .find(|item| item["id"] == file)
                    .map(|item| field(item, "path"))
                    .unwrap_or_default();
                let mut lines = vec![path.into()];
                if clear {
                    lines.push(format!(
                        "{}  {}",
                        l.t("关联档案", "Linked records"),
                        doc["linked_records"]
                    ));
                    lines.push(format!(
                        "{}  {}    {}  {}    {}  {}",
                        l.t("撤回正文交接", "Revoke text grants"),
                        doc["handoffs"],
                        l.t("移除重访线索", "Remove clues"),
                        doc["clues"],
                        l.t("移除材料建议", "Remove proposals"),
                        doc["groups"]
                    ));
                    lines.push(l.t("所有副本共用这份正文。保留人工摘要、已确认字段、原件和备份。",
                        "Clears shared text for every copy. Keeps manual summaries, accepted facts, originals and backups.").into());
                    self.sheet(
                        l.t("清除正文缓存", "Clear text cache"),
                        lines,
                        Some(Confirm::ClearText(doc)),
                        None,
                    );
                } else {
                    for (i, page) in field(&doc, "body").split('\u{c}').enumerate() {
                        lines.push(String::new());
                        if doc["method"] != "index" {
                            let direct = doc["method"] == "pdf"
                                || field(&doc, "pdf_pages")
                                    .split(',')
                                    .any(|s| s.parse::<usize>() == Ok(i + 1));
                            lines.push(format!(
                                "{} {}    {}",
                                l.t("页", "Page"),
                                i + 1,
                                if direct { "PDF" } else { "OCR" }
                            ));
                        }
                        lines.extend(page.lines().map(String::from));
                    }
                    self.sheet(l.t("正文", "Text"), lines, None, None);
                }
            }
            Command::Ocr => {
                let mut items = vec![];
                let mut seen = std::collections::HashSet::new();
                for file in array(&self.record, "files") {
                    if file["state"] != "available"
                        || file["extraction_state"] == "indexed"
                        || !matches!(
                            field(file, "media_type"),
                            "application/pdf" | "image/png" | "image/jpeg" | "image/bmp"
                        )
                    {
                        continue;
                    }
                    let key = field(file, "id");
                    if !seen.insert(key) {
                        continue;
                    }
                    let path = field(file, "path");
                    items.push((
                        format!("{}  {}", icons::OCR, super::view::tail(path, 62)),
                        Command::LanguageFor(key.to_owned()),
                    ));
                }
                ensure!(!items.is_empty(), "请选择未索引的 PDF 或图片");
                if items.len() == 1 {
                    return self.command(items.remove(0).1);
                }
                self.menu(l.t("识别附件", "Read attachment"), items, false, None);
            }
            Command::LanguageFor(file) => {
                let choices = [
                    (l.t("自动", "Auto"), "auto"),
                    (l.t("简体中文", "Chinese"), "zh"),
                    ("English", "en"),
                ];
                self.menu(
                    l.t("识别语言", "Recognition language"),
                    choices
                        .into_iter()
                        .map(|(label, language)| {
                            (
                                label.to_owned(),
                                Command::Recognize(file.clone(), language.into()),
                            )
                        })
                        .collect(),
                    false,
                    None,
                );
            }
            Command::Recognize(file, language) => self.work_on(Request::Ocr(id, file, language))?,
            Command::Model | Command::Access => {
                ensure!(!id.is_empty(), "请选择档案");
                let ask = matches!(cmd, Command::Model);
                if self.record["privacy"] == "request" {
                    if ask {
                        self.prompt(Input::Provider);
                    } else {
                        model::set_access(self.db, &id, false)?;
                        self.refresh(&id)?;
                        self.message = l.t("仅本地", "Local only").into();
                    }
                } else {
                    let preview = model::access_preview(self.db, &id)?;
                    self.sheet(
                        l.t("允许逐次询问", "Allow per-request prompts"),
                        vec![
                            field(&preview, "title").into(),
                            l.t(
                                "本机模型与 MCP    每次交接前确认",
                                "Local model and MCP    Confirm each handoff",
                            )
                            .into(),
                        ],
                        Some(Confirm::Access(id, ask)),
                        None,
                    );
                }
            }
            Command::Snapshot => {
                if let Some(path) = db::snapshot_path(self.db)? {
                    self.menu(
                        "Prometheus",
                        vec![
                            (
                                l.t("查看情报", "Browse").into(),
                                Command::Desk(Page::Prometheus),
                            ),
                            (
                                l.t("更换快照", "Choose snapshot").into(),
                                Command::Write(Input::Snapshot),
                            ),
                            (
                                format!(
                                    "{}  {}",
                                    l.t("断开", "Disconnect"),
                                    super::view::tail(&path.to_string_lossy(), 48)
                                ),
                                Command::ForgetSnapshot,
                            ),
                        ],
                        false,
                        None,
                    );
                } else {
                    self.prompt(Input::Snapshot);
                }
            }
            Command::ForgetSnapshot => {
                db::set_snapshot(self.db, None)?;
                self.desk = None;
                self.previous_desk = None;
                self.message = l.t("已断开快照", "Disconnected").into();
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    pub fn plan_question(&mut self, text: String) -> Result<()> {
        let mut args = self.provider.split_whitespace();
        let model = args.next().context("请输入本机模型名称")?;
        let port = args
            .next()
            .unwrap_or("11434")
            .parse()
            .context("请检查端口")?;
        ensure!(args.next().is_none(), "请输入模型名和端口");
        let plan = model::prepare(self.db, self.id(), &text, model, port)?;
        let data = plan.preview();
        let info = &data["text"];
        let l = self.look;
        let mut lines = vec![
            format!("{model}    {}", field(&data, "endpoint")),
            String::new(),
            field(info, "title").into(),
            field(info, "question").into(),
            String::new(),
        ];
        for fact in array(info, "evidence") {
            lines.push(format!(
                "[{}]  {}  {}",
                fact["source"],
                field(fact, "field"),
                field(fact, "value")
            ));
        }
        self.sheet(
            l.t("单次发送", "Send once"),
            lines,
            Some(Confirm::Model(Box::new(plan))),
            None,
        );
        Ok(())
    }
}
