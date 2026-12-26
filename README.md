# P.A.N.T.H.E.O.N. 万神殿
## Project 00 — Olympus v1.0.2

Built for one. Open to everyone.  
为一人而生，向所有人开放。

Olympus 是一个离线终端工作台。你可以原地登记竞赛、课程、开源贡献、科研和私人项目，把灵感、实验、论文、奖项与原件关联起来。每条档案用 UUID 标识。文件树、展厅、时间线和关系图使用同一份档案。

**Personal Archive and Network of Tools for Human Exploration, Organization and Navigation**

个人档案与工具网络，服务于人的探索、整理与知识导航。

**Preserve. Associate. Navigate. Think. Hypothesize. Experiment. Observe. Notice.**

保存、关联、探寻、思考、假设、实验、观察、发现。

从原件出发，可以关联项目、检索背景、记录想法、提出假设、登记实验、保存观测，再把发现写成新灵感。每一步都可独立使用。

## 五分钟演示

Windows 解压后双击 Olympus.exe，在独立工作台中选择“演示”。在 PowerShell 7 中可直接运行以下命令。Linux 把 `.\Olympus.exe` 换成 `./olympus`。

```powershell
.\Olympus.exe --demo
.\Olympus.exe --workspace demo search "星桥 type:award year:2025" --json
.\Olympus.exe --demo ask "我有哪些国奖"
.\Olympus.exe --demo search "示波器 status:paused"
.\Olympus.exe --demo view graph "双峰"
.\Olympus.exe --demo revisit "示波器"
.\Olympus.exe --demo yearbook 2025
.\Olympus.exe --demo prometheus "传感 year:2027"
.\Olympus.exe --demo export "type:award" --format markdown
.\Olympus.exe about --fun
```

1. 在工作台按 `/` 搜索 `SB25`，按 Enter 查看奖项、证书、年份与分工。按 Esc 返回，按 F2 切换四视图。1、2、3 分别切换到导航、列表和档案。数字文件名 001.bmp 的内容来自合成位图，奖项与年份由人工字段提供。
2. 按 `i` 查询国奖。星桥有已核验证据。远帆的年份有冲突，时间线保留“日期未知”。进入档案查看来源和缺口。
3. 搜索“示波器”，选择暂停的实验。通过关系图查看原始想法和新实验台。设备是否可用仍需实际验证。
4. 按 `F4` 进入工具。`4` 回看搁置实验，`5` 翻阅年鉴，`6` 检索导师与招生证据。`1` 至 `3` 是演示进程、仓库和设备。`7` 只显示演示附件。再次按 `F4` 返回。
5. 按 `q` 退出。再次启动，选择“新建空库”并输入独立名称。新建时不会扫描磁盘。按 `r` 预览目录，登记后按 `s` 预览并确认扫描。索引期间按 `x` 取消，重试会复用已完成的批次。

更多操作见 [工作台指南](docs/tui.md)、[档案、证据与检索命令](docs/catalog.md) 和 [工具与本机扩展](docs/extensions.md)。帮助 → 关于包含名称与理念、另一种解释。按 F3 切换六套配色。浅色示例为 `--demo --theme vellum`，默认主题为 Obsidian Gold。可用 `--lang en` 切换界面，`--no-color` 或环境变量 `NO_COLOR` 关闭颜色。

## 接入整理工具

使用 Codex 等 MCP 客户端时，在文件页按 `m` 标记文件，按 `g` 预览并授权。客户端返回建议后，再按 `g` 审核。也可以选中已有档案交接已核实字段。连接方式与命令见 [MCP 交接](docs/harness.md)。

## 安装与存储

- Windows 独立窗口在导航时直接读取快捷键，在搜索、录入和命令筛选时接收输入法文字。`q` 或 `Q` 退出。输入框里的字母保留原样。
- Windows 工作台单独加载 TT2020 Style E 和系统仿宋，按 Ctrl 加 + 或 - 改变字号，Ctrl+0 复原。用 `--window` 指定独立窗口，`--terminal` 留在当前终端。两种方式共用工作区和快捷键。
- Windows x64 运行解压后的 Olympus.exe。程序内嵌图标，快捷方式也可选用同目录的 olympus.ico。默认在程序所在的非系统固定盘保存数据。例如程序位于 E 盘，工作区就在 `E:\Pantheon\%USERNAME%\workspaces`。程序在系统盘或非固定盘时，会依次查找 E、D 盘的非系统固定卷。找不到时请指定数据目录。升级时若更换了程序盘符，可用 OLYMPUS_HOME 指向原库。
- Linux x64 解压后执行 `chmod +x olympus`，然后 `./olympus`。桌面图标可选用同目录的 olympus.png。在 Arch Linux 上可用 `install -Dm755 olympus "$HOME/.local/bin/olympus"`，再用完整路径或已在 PATH 中的 olympus 启动。需要 glibc、libgcc 和终端，定位文件需要 xdg-open。默认位置为 `${XDG_DATA_HOME:-~/.local/share}/pantheon/workspaces`。
- 通过进程环境变量 `OLYMPUS_HOME` 选择所有库的父目录。Windows 示例为 `$env:OLYMPUS_HOME='E:\ArchiveData\Pantheon\workspaces'`，Linux 示例为 `export OLYMPUS_HOME=/data/pantheon/workspaces`。见 [环境示例](config.example.env)。更换目录只切换数据位置，不自动搬迁原库。请选择个人可写、未同步、位于所有 Git 工作树之外的绝对目录。
- 每个工作区使用自己的 `olympus.sqlite`。无参数进入工作区选择。CLI 省略工作区时使用 personal。demo 为显式只读演示，第一次运行自动生成。需要一份全新演示时，指定新的空目录并运行 `olympus --workspace demo init`。
- 卸载只需移除程序文件。Arch 手工安装时移除对应的 `~/.local/bin/olympus`。数据库、备份和原件全部保留。程序不改 shell 配置，不自启。

## 本机文件

在自己的工作区按 `F5` 浏览本机文件，按 `/` 搜索名称和路径，`Enter` 查看详情，`o` 定位到父目录。文件页按需读取，每页 128 项。启动进入总览。已有专题原件时，F5 默认列出精选文件，按 `a` 在精选与全部之间切换。在档案中按 `f` 只看这条档案的原件。

```sh
olympus --workspace sandbox init
olympus --workspace sandbox inventory add "/data/notes" "/data/papers"
olympus --workspace sandbox inventory stats
olympus --workspace sandbox inventory find "实验 2026" --limit 50
olympus --workspace sandbox inventory sources
olympus --workspace sandbox inventory refresh
olympus --workspace sandbox inventory forget 1
```

把示例路径和来源编号替换为自己的选择。文件目录只记录名称、位置、大小与修改时间。按来源刷新，Ctrl+C 取消。添加的路径不会成为移动操作的授权范围。移除来源要确认，原件和旧备份保留。要索引正文或关联实验，另行登记具体资料目录。

## 登记与文件操作

下面使用独立工作区 sandbox。请将示例路径换成准备登记的目录，各目录不要重叠。

```sh
olympus --workspace sandbox init
olympus --workspace sandbox preview "./fixtures/demo-project"
olympus --workspace sandbox register "./fixtures/demo-project"
olympus --workspace sandbox roots
olympus --workspace sandbox scan
olympus --workspace sandbox search "示波器" --json
olympus --workspace sandbox show RECORD_ID
olympus --workspace sandbox open RECORD_ID
```

- 登记只授权选定目录。通过 `register PATH --project UUID` 把更多目录关联到同一项目。目录可分别为 Git 工作树。只需文件索引可用 `add-root PATH`。用 `remove-root ROOT_ID` 确认移除索引，原件和备份保留。
- 默认定位到所在目录。仅 `open RECORD_ID --original` 请求打开允许的格式。按 `c` 识别图片或 PDF，核对后加入索引，按 `v` 查看正文。可为照片手工命名并关联证据。改档案标题不会改文件名。
- B 级权限仅支持同卷、单文件、已授权目录内的移动及改名。用 `move SOURCE TARGET`，核对路径、数量和冲突后在交互终端键入 YES。回车、冲突或管道输入均取消。先用 `operations` 找到操作 ID，再用 `undo OPERATION_ID` 预览撤销。不能覆盖、删除或自动批处理。
- 意外中断后先用 `recover` 核对待处理日志。只在源与目标状态明确、文件标识和哈希一致时修复数据库。两端都存在或都不可用时保留 pending，请保留现场并检查卷连接、路径与备份。

## 升级、备份与恢复

升级前关闭旧版，保留原目录，将新版解压到新的程序目录。沿用原来的 `OLYMPUS_HOME`。首次打开旧的非演示工作区时，Olympus 在其 `backups` 目录写入经过校验的 `before-v2-*.sqlite` 或对应旧结构版本的快照，再以事务迁移。预留至少一份数据库的空间。失败时保留现场，先检查磁盘空间和工作区权限。

用 `doctor` 检查完整性、外键与迁移版本。需要回退时，用原来的程序和升级前的快照恢复到新名称。不要把升级后的数据库交给旧程序改写。

```sh
olympus --workspace sandbox doctor
olympus --workspace sandbox backup
olympus --workspace recovered restore "BACKUP_PATH"
olympus --workspace recovered roots
olympus --workspace recovered search "" --json
olympus --workspace sandbox export "type:award" --format json
```

backup 使用 SQLite 快照，返回工作区 backups 下的文件。将 BACKUP_PATH 换成该文件路径。恢复前校验数据库，恢复目标必须为新名称。恢复后模型权限恢复为仅本地，Prometheus 快照连接清空。先核对记录、索引根与原件位置，再决定是否扫描。备份包含敏感信息，不含库外原件，原件另行备份。不要在程序运行时只复制 sqlite 主文件。导出清单不包含原件、UUID、绝对路径和私密备注，个人清单还会隐藏标题。完整恢复必须使用备份。

查询支持 UTF-8 JSON，诊断写入标准错误。退出码 0 表示成功，2 为参数或操作条件不符，3 为空结果或记录不存在，4 为路径离线，5 为无权访问，6 为取消，7 为扫描部分失败，8 为数据库异常。明细见命令输出。

## 从源码构建

需要稳定版 Rust、Cargo、系统 C 工具链。SQLite 随依赖编译。Windows MSVC 构建需要 Windows SDK 的 rc.exe，可在开发者 PowerShell 中构建。Windows GNU 目标使用 windres。若工具不在 PATH 中，设置 RC 指向资源编译器。在 Arch 可准备 rust、base-devel 和 Git。首次获取公开依赖需要网络，运行程序无需网络或 API 密钥。

```sh
cargo fetch --locked
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
cargo build --locked --offline --release
```

可设置 CARGO_HOME、RUSTUP_HOME、CARGO_TARGET_DIR、TEMP 和 TMP 指向非系统盘独立目录。Linux 使用 TMPDIR。默认构建产物为 target/release/olympus 或 olympus.exe。跨平台构建、合成验收和已知限制见 [测试记录](docs/TESTING.md)。

## 当前边界

仅处理本地授权根。支持不超过 1 MiB 的 UTF-8 txt、md、rst、log、csv、tsv、org、tex 正文。中文按子串检索，英文缩写按 ASCII 忽略大小写。引用式查询支持明确的关键词、筛选器和部分中文获奖问题。`i` 始终在工作区内检索。`I` 可在逐次确认后向可信的本机模型提问。模型、语言包、Git 和外部情报库按需自备。Olympus 不连接云端模型，不采集遥测。外部客户端可能使用远程模型，交接前请核对材料和客户端配置。

[隐私](PRIVACY.md)　[安全](SECURITY.md)　[依赖](DEPENDENCIES.txt)　[MIT](LICENSE)　[变更](CHANGELOG.md)

Olympus 源码采用 MIT 许可证。第三方字体和图标沿用[各自的许可](LICENSE-OPTIONS.md)。

