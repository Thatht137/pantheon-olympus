mod brand;
mod catalog;
mod db;
mod demo;
mod files;
mod harness;
mod journal;
mod materials;
mod memory;
mod model;
mod monitor;
mod prometheus;
mod tasks;
mod ui;
mod workspace;

use anyhow::{ensure, Context, Result};
use clap::{Parser, Subcommand};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    name = "olympus",
    version,
    about = "P.A.N.T.H.E.O.N. Olympus 本地档案工作台",
    disable_help_subcommand = true
)]
struct Args {
    #[arg(long, global = true, conflicts_with = "demo")]
    workspace: Option<String>,
    #[arg(long, global = true)]
    demo: bool,
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true)]
    no_color: bool,
    #[arg(long, help = "使用原版工作台布局")]
    classic: bool,
    #[arg(long, conflicts_with_all=["workspace","demo"],help="选择工作区")]
    choose: bool,
    #[cfg(windows)]
    #[arg(
        long,
        conflicts_with = "terminal",
        help = "在 Olympus 独立窗口中打开工作台"
    )]
    window: bool,
    #[cfg(windows)]
    #[arg(long, help = "在当前终端打开工作台")]
    terminal: bool,
    #[arg(
        long,
        global = true,
        value_enum,
        default_value = "obsidian",
        help = "工作台配色"
    )]
    theme: ui::Theme,
    #[arg(long,global=true,value_parser=["zh","en"],default_value="zh")]
    lang: String,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "名称与理念")]
    About {
        #[arg(long)]
        fun: bool,
    },
    #[command(about = "以标准输入输出接入 MCP 客户端")]
    Mcp,
    #[command(about = "材料授权与建议审核")]
    Harness {
        #[command(subcommand)]
        action: harness::Action,
    },
    #[command(about = "预览旧库迁移，--apply 备份并升级")]
    Upgrade {
        #[arg(long)]
        apply: bool,
    },
    #[command(about = "初始化空库，不扫描磁盘")]
    Init,
    #[command(about = "原地登记项目目录，--project 追加目录")]
    Register {
        path: PathBuf,
        #[arg(long)]
        project: Option<String>,
    },
    #[command(about = "仅预览目录规模和排除项")]
    Preview {
        path: PathBuf,
    },
    #[command(about = "添加独立索引根，不创建项目")]
    AddRoot {
        path: PathBuf,
    },
    Roots,
    #[command(about = "仅移除索引，不删除原件")]
    RemoveRoot {
        id: String,
    },
    #[command(about = "本地文件目录，只索引名称、路径、大小和修改时间")]
    Inventory {
        #[command(subcommand)]
        action: InventoryAction,
    },
    #[command(about = "增量扫描已登记根目录，Ctrl+C 取消")]
    Scan,
    Search {
        #[arg(default_value = "")]
        query: String,
    },
    Show {
        id: String,
    },
    EvidenceList {
        id: String,
    },
    Neighbors {
        id: String,
    },
    Timeline {
        #[arg(default_value = "")]
        query: String,
    },
    View {
        #[arg(value_parser=["tree","museum","timeline","graph"])]
        name: String,
        #[arg(default_value = "")]
        query: String,
        #[arg(long)]
        selected: Option<String>,
    },
    #[command(about = "本机模型逐次询问权限")]
    Access {
        id: String,
        #[arg(value_parser=["local","request"])]
        mode: String,
    },
    #[command(about = "单档案本机问答，--send 预览并确认后发送一次")]
    Model {
        id: String,
        question: String,
        #[arg(long)]
        name: String,
        #[arg(long, default_value_t = 11434)]
        port: u16,
        #[arg(long)]
        send: bool,
    },
    #[command(
        visible_alias = "ocr",
        about = "本地文字识别，--apply 预览并确认后写入索引"
    )]
    Extract {
        id: String,
        #[arg(long)]
        file: Option<String>,
        #[arg(long,default_value="auto",value_parser=["auto","zh","en"])]
        language: String,
        #[arg(long)]
        apply: bool,
    },
    #[command(about = "阅读索引正文，--clear 仅清除识别结果")]
    Text {
        id: String,
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        clear: bool,
    },
    #[command(about = "已登记仓库的只读状态")]
    Git,
    #[command(about = "采样 CPU、内存与进程")]
    Monitor,
    #[command(about = "本机设备与存储")]
    Devices,
    #[command(about = "按主题重访搁置实验与关联平台")]
    Revisit {
        #[arg(default_value = "")]
        query: String,
    },
    #[command(about = "按事件年份编年，0 表示日期未知")]
    Yearbook {
        #[arg(value_parser=clap::value_parser!(i32).range(0..=9999))]
        year: Option<i32>,
    },
    #[command(about = "只读检索 Prometheus 静态快照")]
    Prometheus {
        #[arg(default_value = "")]
        query: String,
        #[arg(long, conflicts_with = "forget")]
        source: Option<PathBuf>,
        #[arg(long, requires = "source", help = "仅在当前工作区记住快照路径")]
        remember: bool,
        #[arg(long, help = "移除当前工作区的快照设置")]
        forget: bool,
    },
    #[command(about = "离线引用检索")]
    Ask {
        query: String,
    },
    #[command(about = "定位所在目录，--original 显式打开安全格式")]
    Open {
        id: String,
        #[arg(long)]
        original: bool,
    },
    #[command(about = "创建记录，传入 JSON 对象")]
    Create {
        data: String,
    },
    Update {
        data: String,
    },
    Tag {
        data: String,
    },
    Alias {
        data: String,
    },
    Event {
        data: String,
    },
    Evidence {
        data: String,
    },
    Link {
        data: String,
    },
    Attach {
        data: String,
    },
    #[command(about = "预览同卷移动或改名，交互确认后执行")]
    Move {
        source: PathBuf,
        target: PathBuf,
    },
    Undo {
        id: String,
    },
    Operations,
    Recover,
    #[command(about = "脱敏导出到标准输出，不含原件")]
    Export {
        #[arg(default_value = "")]
        query: String,
        #[arg(long,default_value="json",value_parser=["json","markdown","md"])]
        format: String,
    },
    #[command(about = "核查工作区结构和关联")]
    Doctor,
    Backup,
    #[command(about = "从可信本地备份恢复至新工作区")]
    Restore {
        source: PathBuf,
    },
}

fn register(db: &Connection, path: &Path) -> Result<Value> {
    register_path(db, path, None, false)
}

fn register_path(
    db: &Connection,
    path: &Path,
    project: Option<&str>,
    metadata: bool,
) -> Result<Value> {
    ensure!(!db::is_demo(db), "演示模式禁止登记真实目录");
    let tx = db.unchecked_transaction()?;
    let id = project
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let title = if project.is_some() {
        tx.query_row(
            "SELECT title FROM records WHERE id=? AND kind='project'",
            [&id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .context("项目不存在")?
    } else {
        let title = path
            .canonicalize()?
            .file_name()
            .and_then(|s| s.to_str())
            .context("请选择项目子目录")?
            .to_string();
        tx.execute(
            "INSERT INTO records(id,kind,title) VALUES(?,'project',?)",
            [&id, &title],
        )?;
        tx.execute(
            "INSERT INTO events(id,record_id,kind,precision) VALUES(?,?,'active','unknown')",
            [Uuid::new_v4().to_string(), id.clone()],
        )?;
        title
    };
    let root = files::add_root(&tx, path, Some(&id))?;
    let stored = root["path"].as_str().context("缺少目录")?;
    tx.execute(
        "INSERT INTO project_paths VALUES(?,?,?)",
        params![id, stored, path.join(".git").exists()],
    )?;
    let watching =
        metadata && files::inventory::track_project(&tx, root["id"].as_str().context("目录无效")?)?;
    tx.commit()?;
    Ok(json!({"id":id,"title":title,"path":stored,"root_id":root["id"],"metadata":watching}))
}

fn confirm(plan: &Value) -> Result<bool> {
    eprintln!("{}", serde_json::to_string_pretty(plan)?);
    if plan["conflict"] == true || !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Ok(false);
    }
    eprint!("仅执行以上清单？输入 YES 确认，其他输入取消 [默认取消] ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer.trim() == "YES")
}

fn listing(db: &Connection, operations: bool) -> Result<Value> {
    let sql = if operations {
        "SELECT json_object('id',id,'kind',kind,'state',state,'created_at',created_at) FROM operations ORDER BY rowid DESC"
    } else {
        "SELECT json_object('id',id,'path',path,'state',state,'record_id',record_id,'last_scan',last_scan) FROM roots ORDER BY path"
    };
    let mut stmt = db.prepare(sql)?;
    let mut rows = stmt.query([])?;
    let mut values = vec![];
    while let Some(row) = rows.next()? {
        values.push(serde_json::from_str(&row.get::<_, String>(0)?)?);
    }
    Ok(Value::Array(values))
}

#[derive(Subcommand)]
enum InventoryAction {
    #[command(about = "添加或更新指定目录和单文件，不读取正文")]
    Add {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    #[command(about = "刷新已选来源，Ctrl+C 取消")]
    Refresh,
    #[command(about = "查看来源")]
    Sources,
    #[command(about = "列出最近更新")]
    Recent {
        #[arg(default_value = "")]
        query: String,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    #[command(about = "设置打开界面时自动更新已选来源")]
    Watch {
        #[arg(value_parser=["on","off"])]
        mode: String,
    },
    #[command(about = "指定项目父目录，只读发现其一级子目录并登记文件索引来源")]
    Projects { path: PathBuf },
    #[command(about = "查看收录数量")]
    Stats,
    #[command(about = "查找文件")]
    Find {
        #[arg(default_value = "")]
        query: String,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    #[command(about = "移除本地文件目录索引，保留原件")]
    Forget { id: i64 },
}

fn inventory_action(db: &Connection, action: InventoryAction) -> Result<Value> {
    use files::inventory;
    use InventoryAction::*;
    let paths = match action {
        Stats => {
            return Ok(
                json!({"files":inventory::count(db)?,"sources":inventory::sources(db)?.as_array().map_or(0,Vec::len)}),
            )
        }
        Sources => return inventory::sources(db),
        Recent {
            query,
            offset,
            limit,
        } => return inventory::recent(db, &query, offset, limit),
        Watch { mode } => {
            inventory::watch::configure(db, mode == "on")?;
            return Ok(json!({"watch":inventory::watch::enabled(db)?}));
        }
        Projects { path } => return Ok(json!({"projects":inventory::watch::projects(db,&path)?})),
        Find {
            query,
            offset,
            limit,
        } => return inventory::list(db, &query, offset, limit),
        Forget { id } => {
            let sources = inventory::sources(db)?;
            let item = sources
                .as_array()
                .and_then(|rows| rows.iter().find(|r| r["id"] == id))
                .context("来源不存在")?;
            if !confirm(&json!({"remove_index_only":item,"originals":"保留","backups":"保留"}))?
            {
                return Ok(json!({"cancelled":true}));
            }
            inventory::forget(db, id)?;
            return Ok(json!({"removed":true}));
        }
        Add { paths } => paths,
        Refresh => {
            inventory::watch::discover(db)?;
            inventory::sources(db)?
                .as_array()
                .context("无法获取来源")?
                .iter()
                .filter_map(|row| row["path"].as_str().map(PathBuf::from))
                .collect()
        }
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let c = cancel.clone();
    ctrlc::set_handler(move || c.store(true, Ordering::Relaxed))?;
    let mut reports = Vec::new();
    let mut errors = 0u64;
    for (index, path) in paths.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut item = match inventory::index(db, path, &cancel) {
            Ok(report) => report,
            Err(e) if paths.len() == 1 => return Err(e),
            Err(_) => json!({"failed":true,"errors":1}),
        };
        errors += item["errors"].as_u64().unwrap_or(0);
        item["index"] = json!(index);
        reports.push(item);
    }
    Ok(
        json!({"reports":reports,"files":inventory::count(db)?,"errors":errors,
        "cancelled":cancel.load(Ordering::Relaxed)}),
    )
}

impl Args {
    fn native(&self) -> bool {
        #[cfg(windows)]
        return self.command.is_none()
            && (self.window
                || (!self.terminal && io::stdin().is_terminal() && io::stdout().is_terminal()));
        #[cfg(not(windows))]
        false
    }
}

fn run(args: Args) -> Result<u8> {
    use Command::*;
    let english = args.lang == "en";
    let no_color = args.no_color || std::env::var_os("NO_COLOR").is_some();
    let mut look = ui::Look::new(no_color, english);
    look.theme = args.theme;
    if let Some(About { fun }) = args.command {
        if fun {
            if io::stdin().is_terminal() && io::stdout().is_terminal() && !args.json {
                ui::about_fun(look)?;
            } else if args.json {
                println!("{}", json!({"en":brand::FUN[0].0,"zh":brand::FUN[0].1}));
            } else {
                println!("{}\n{}", brand::FUN[0].0, brand::FUN[0].1);
            }
        } else if args.json {
            println!(
                "{}",
                json!({"name":brand::NAME,"philosophy":brand::PHILOSOPHY})
            );
        } else {
            println!("P.A.N.T.H.E.O.N.  Olympus {}\n{}\n个人档案与工具网络，服务于人的探索、整理与知识导航。\n{}\n保存、关联、探寻、思考、假设、实验、观察、发现。",env!("CARGO_PKG_VERSION"),brand::NAME,brand::PHILOSOPHY);
        }
        return Ok(0);
    }
    let native = args.native();
    let workspace = if args.demo {
        Some("demo".to_owned())
    } else {
        args.workspace
    };
    let Some(command) = args.command else {
        ui::run(workspace, look, native, args.classic, args.choose)?;
        return Ok(0);
    };
    if matches!(command, Mcp | Harness { .. }) {
        ensure!(
            workspace.is_some() && workspace.as_deref() != Some("demo"),
            "请明确指定本地工作区"
        );
    }
    let name = workspace.unwrap_or_else(|| "personal".to_owned());
    if let Upgrade { apply } = command {
        ensure!(name != "demo", "演示库随版本生成");
        if let Some(plan) = db::upgrade::plan(&name)? {
            if apply {
                db::upgrade::apply(&plan)?;
            }
            println!("{}", json!({"workspace":name,"plan":plan,"upgraded":apply}));
        } else {
            println!("{}", json!({"workspace":name,"current":true}));
        }
        return Ok(0);
    }
    if let Restore { source } = command {
        db::restore(&name, &source)?;
        println!("{}", json!({"workspace":name,"restored":true}));
        return Ok(0);
    }
    let demo = name == "demo";
    let db = db::open(&name, demo || matches!(command, Init))?;
    if demo {
        ensure!(
            matches!(
                command,
                Init | Doctor
                    | Roots
                    | Search { .. }
                    | Show { .. }
                    | EvidenceList { .. }
                    | Neighbors { .. }
                    | Timeline { .. }
                    | View { .. }
                    | Ask { .. }
                    | Text { clear: false, .. }
                    | Git
                    | Monitor
                    | Devices
                    | Revisit { .. }
                    | Yearbook { .. }
                    | Prometheus {
                        source: None,
                        remember: false,
                        forget: false,
                        ..
                    }
                    | Open { .. }
                    | Export { .. }
            ),
            "演示库只允许查询和访问演示附件"
        );
    }
    let edit = |action: &str, data: &str| -> Result<Value> {
        let value: Value = serde_json::from_str(data).context("参数需要 JSON 对象")?;
        ensure!(value.is_object(), "参数需要 JSON 对象");
        catalog::edit(&db, action, &value)
    };
    let value = match command {
        Init => json!({"workspace":name,"ready":true}),
        Register { path, project } => {
            let preview = files::preview_root(&db, &path)?;
            if !args.json {
                eprintln!("{preview}");
            }
            let mut value = if project.is_some() {
                register_path(&db, &path, project.as_deref(), false)?
            } else {
                register(&db, &path)?
            };
            value["preview"] = preview;
            value
        }
        Preview { path } => files::preview_root(&db, &path)?,
        AddRoot { path } => {
            let preview = files::preview_root(&db, &path)?;
            let mut value = files::add_root(&db, &path, None)?;
            value["preview"] = preview;
            value
        }
        Roots => listing(&db, false)?,
        Mcp => {
            harness::serve(&db)?;
            return Ok(0);
        }
        Harness { action } => harness::run(&db, action)?,
        Inventory { action } => inventory_action(&db, action)?,
        RemoveRoot { id } => {
            let root = listing(&db, false)?
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["id"] == id)
                .cloned()
                .context("根目录不存在")?;
            if confirm(&json!({"remove_index_only":root,"originals":"保留","backups":"保留"}))?
            {
                files::remove_root(&db, &id)?
            } else {
                json!({"cancelled":true})
            }
        }
        Scan => {
            let cancel = Arc::new(AtomicBool::new(false));
            let c = cancel.clone();
            ctrlc::set_handler(move || c.store(true, Ordering::Relaxed))?;
            files::scan(&db, &cancel, |_| {})?
        }
        Search { query } => catalog::search(&db, &query)?,
        Show { id } => catalog::get_record(&db, &id)?,
        EvidenceList { id } => catalog::get_evidence(&db, &id)?,
        Neighbors { id } => catalog::neighbors(&db, &id)?,
        Timeline { query } => catalog::timeline(&db, &query)?,
        View {
            name,
            query,
            selected,
        } => catalog::view(&db, &name, &query, selected.as_deref())?,
        Ask { query } => catalog::ask(&db, &query)?,
        Access { id, mode } => {
            let allow = mode == "request";
            if !allow || confirm(&model::access_preview(&db, &id)?)? {
                model::set_access(&db, &id, allow)?
            } else {
                json!({"cancelled":true})
            }
        }
        Model {
            id,
            question,
            name,
            port,
            send,
        } => {
            let plan = model::prepare(&db, &id, &question, &name, port)?;
            if !send {
                plan.preview()
            } else if confirm(&plan.preview())? {
                let cancel = Arc::new(AtomicBool::new(false));
                let c = cancel.clone();
                ctrlc::set_handler(move || c.store(true, Ordering::Relaxed))?;
                plan.send(&db, &cancel)?
            } else {
                json!({"cancelled":true})
            }
        }
        Extract {
            id,
            file,
            language,
            apply,
        } => {
            let cancel = Arc::new(AtomicBool::new(false));
            let c = cancel.clone();
            ctrlc::set_handler(move || c.store(true, Ordering::Relaxed))?;
            let preview = files::extract::preview(&db, &id, file.as_deref(), &language, &cancel)?;
            let plan = preview.details();
            if !apply {
                plan
            } else if confirm(&plan)? && !cancel.load(Ordering::Relaxed) {
                preview.apply(&db)?
            } else {
                json!({"cancelled":true})
            }
        }
        Text { id, file, clear } => {
            let value = files::extract::indexed(&db, &id, file.as_deref())?;
            if !clear {
                value
            } else {
                if confirm(
                    &json!({"clear_extraction":value["file_id"],"linked_records":value["linked_records"],
                        "revoke_text_requests":value["handoffs"],"remove_clues":value["clues"],"remove_proposals":value["groups"],
                        "summaries":"保留人工摘要和已确认字段","originals":"保留","backups":"保留"}),
                )? {
                    files::extract::clear(&db, &value)?
                } else {
                    json!({"cancelled":true})
                }
            }
        }
        Git => monitor::repositories(&db)?,
        Monitor => {
            let mut sampler = monitor::Sampler::default();
            if !demo {
                sampler.sample(false)?;
                std::thread::sleep(std::time::Duration::from_millis(400));
            }
            sampler.sample(demo)?
        }
        Devices => monitor::devices(demo)?,
        Revisit { query } => journal::revisit(&db, &query)?,
        Yearbook { year } => journal::yearbook(&db, year)?,
        Prometheus {
            query,
            source,
            remember,
            forget,
        } => {
            if forget {
                db::set_snapshot(&db, None)?;
                json!({"removed":true})
            } else {
                let path = source.or(db::snapshot_path(&db)?);
                let results = prometheus::browse(&db, path.as_deref(), &query)?;
                if remember {
                    db::set_snapshot(&db, path.as_deref())?;
                }
                results
            }
        }
        Open { id, original } => files::open(&db, &id, original)?,
        Create { data } => edit("create", &data)?,
        Update { data } => edit("update", &data)?,
        Tag { data } => edit("tag", &data)?,
        Alias { data } => edit("alias", &data)?,
        Event { data } => edit("event", &data)?,
        Evidence { data } => edit("evidence", &data)?,
        Link { data } => edit("link", &data)?,
        Attach { data } => edit("attach", &data)?,
        Move { source, target } => execute(&db, files::preview_move(&db, &source, &target)?)?,
        Undo { id } => execute(&db, files::preview_undo(&db, &id)?)?,
        Operations => listing(&db, true)?,
        Recover => files::recover(&db)?,
        Export { query, format } => {
            println!("{}", catalog::export(&db, &query, &format)?);
            return Ok(0);
        }
        Doctor => db::doctor(&db)?,
        Backup => json!({"backup":db::backup(&db)?}),
        About { .. } | Restore { .. } | Upgrade { .. } => unreachable!(),
    };
    if args.json {
        println!("{value}");
    } else {
        println!("{}", serde_json::to_string_pretty(&value)?);
    }
    let code = if value.is_null() || value.as_array().is_some_and(Vec::is_empty) {
        3
    } else if value["denied"].as_u64().unwrap_or(0) > 0 {
        5
    } else if value["offline"].as_u64().unwrap_or(0) > 0 {
        4
    } else if value["cancelled"] == true {
        6
    } else if value["errors"].as_u64().unwrap_or(0) > 0 {
        7
    } else {
        0
    };
    Ok(code)
}

fn execute(db: &Connection, plan: Value) -> Result<Value> {
    if confirm(&plan)? {
        files::execute(db, &plan)
    } else {
        Ok(json!({"cancelled":true,"conflict":plan["conflict"]}))
    }
}

fn error_code(e: &anyhow::Error) -> u8 {
    if let Some(err) = e.downcast_ref::<io::Error>() {
        match err.kind() {
            io::ErrorKind::PermissionDenied => return 5,
            io::ErrorKind::NotFound => return 4,
            _ => {}
        }
    }
    let msg = e.to_string();
    if msg.contains("无权限") || msg.contains("拒绝访问") {
        5
    } else if msg.contains("离线") || msg.contains("路径不存在") {
        4
    } else if msg.contains("不存在")
        || msg.contains("未找到")
        || matches!(
            e.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::QueryReturnedNoRows)
        )
    {
        3
    } else if e.is::<rusqlite::Error>()
        || msg.contains("工作区版本")
        || msg.contains("不是 Olympus")
    {
        8
    } else {
        2
    }
}

fn main() -> ExitCode {
    let args = Args::parse();
    let interactive = args.command.is_none() && io::stdin().is_terminal();
    #[cfg(windows)]
    let native = args.native();
    let demo = args.demo || args.workspace.as_deref() == Some("demo");
    match run(args) {
        Ok(code) => code.into(),
        Err(e) => {
            let code = error_code(&e);
            if demo {
                eprintln!("Olympus demo [{code}] {e}");
            } else {
                eprintln!("Olympus [{code}] {e:#}");
            }
            #[cfg(windows)]
            if native {
                ui::alert(&e.to_string());
                return code.into();
            }
            if cfg!(windows) && interactive {
                eprintln!("按 Enter 关闭窗口…");
                let _ = io::stdin().read_line(&mut String::new());
            }
            code.into()
        }
    }
}
