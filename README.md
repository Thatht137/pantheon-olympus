<p align="center">
  <img src="assets/olympus.png" width="108" height="108" alt="Olympus">
</p>
<h1 align="center">Olympus</h1>
<p align="center">
  <b>P.A.N.T.H.E.O.N.　/　Project 00</b><br>
  个人项目与研究档案的离线工作台　<code>2.0.0-rc.6</code><br>
  <sub>A local-first terminal workspace for projects, experiments and the files behind them.</sub>
</p>
<p align="center">
  <a href="#先试一个只读工作区">快速上手</a>　/
  <a href="docs/tui.md">工作台</a>　/
  <a href="docs/catalog.md">命令行</a>　/
  <a href="docs/harness.md">MCP</a>　/
  <a href="PRIVACY.md">隐私</a>　/
  <a href="LICENSE">MIT</a>
</p>

**昨天停在第几份文件？** 打开总览，沿着项目右侧的停点继续，按 <kbd>Enter</kbd> 回到上次那份文档。随手记下一个问题，等下次拿到数据时再来回答。

**半年后，你想继续那个搁置的实验。** 你记得当时缺一台示波器，却想不起文件名。搜「示波器」，翻回实验笔记，沿着关联找到新实验台，下一步就能核对带宽。

Olympus 把项目、灵感、实验、论文和成果放进同一个 SQLite 工作区。原件留在原处。你可以按文件夹找材料，按时间回看进展，也能从一项成果追到它的证据。

## 先试一个只读工作区

已有可执行文件时，Windows 运行 `.\Olympus.exe --demo`，Linux 运行 `./olympus --demo`。也可以用 Rust 从源码启动。

```sh
git clone https://github.com/Thatht137/pantheon-olympus.git
cd pantheon-olympus
cargo run --release --locked -- --demo
```

演示库首次启动时在本机生成，只含虚构项目和附件。按 <kbd>/</kbd> 输入下表中的查询，按 <kbd>Enter</kbd> 查看结果，再选一条进入。

| 想找什么 | 输入 | 可以看到 |
| --- | --- | --- |
| 那张文件名只有数字的证书 | `SB25` | 星桥挑战赛、获奖年份与 `001.bmp` 的关联 |
| 当时为什么停了 | `示波器 status:paused` | 实验笔记里的设备限制 |
| 这一年有哪些奖项 | `type:award year:2025` | 按年份筛选的记录和依据 |

<kbd>F2</kbd> 切换视图　 <kbd>F3</kbd> 切换主题　 <kbd>F4</kbd> 打开工具　 <kbd>Esc</kbd> 返回　 <kbd>?</kbd> 帮助　 <kbd>q</kbd> 退出

<details>
<summary><strong>用命令行试一遍</strong></summary>

下文用 `olympus` 表示可执行文件。在 PowerShell 中可以换成 `.\Olympus.exe`。

```sh
olympus --demo search "星桥 type:award year:2025" --json
olympus --demo ask "我有哪些国奖"
olympus --demo view graph "双峰"
olympus --demo revisit "示波器"
olympus --demo yearbook 2025
olympus --demo prometheus "传感 year:2027"
olympus --demo export "type:award" --format markdown
```

</details>

## 留下自己的第一份档案

首次启动选择“新建空库”，或用 `olympus --choose` 切换工作区。空库从你登记的第一个项目开始。

| 入口 | 用法 |
| --- | --- |
| 工作现场 | <kbd>b</kbd> 置顶项目，<kbd>.</kbd> 写下停点，<kbd>Ctrl+P</kbd> 设为下次入口 |
| 速记 | <kbd>Ctrl+N</kbd> 记想法，<kbd>Tab</kbd> 选择是否保留来源，<kbd>Ctrl+Z</kbd> 撤销 |
| 查找 | <kbd>Ctrl+K</kbd> 搜全库，<kbd>Tab</kbd> 在档案与文件之间切换，<kbd>Esc</kbd> 原路返回 |
| 项目 | <kbd>r</kbd> 预览登记目录和文件名清点，<kbd>s</kbd> 单独授权内容扫描，<kbd>x</kbd> 中断 |
| 变化 | <kbd>F6</kbd> 看自上次以来的更新，<kbd>r</kbd> 合并刚到的条目 |
| 档案 | <kbd>n</kbd> 记一条想法，<kbd>a</kbd> 加别名，<kbd>l</kbd> 查看关联 |
| 原件 | <kbd>F5</kbd> 浏览本机索引，<kbd>f</kbd> 查看档案附件，<kbd>o</kbd> 定位 |
| 工具 | <kbd>F4</kbd> 查看进程、Git、设备、搁置实验、年鉴与 Prometheus 快照 |

**想找回一项成果**，在图书馆定位原件，在材料审核中核对字段与出处，最后从博物馆导出材料清单。**想接续实验**，在科研页记录阻碍和下一步，新条件出现时对照原始记录。详见[日常操作](docs/tui.md)。

**只想按文件名查找**，先用 `inventory add` 给指定目录建立轻量索引。需要正文检索时，再单独登记资料目录并扫描。

**需要协助整理材料**，在文件页用 <kbd>m</kbd> 标记文件，按 <kbd>g</kbd> 预览要交接的内容。客户端返回的建议可逐项审核。详见 [MCP 接入与权限](docs/harness.md)。

## 把常用文档放在一起

在自己的工作区打开项目，按 ↓ 进入文档区。选中 `初测/步骤.md` 和 `复测/步骤.md`，分别按 <kbd>w</kbd>。它们会排到最前面，按 <kbd>[</kbd> 或 <kbd>]</kbd> 调整顺序。停点跟着实际打开的文档走。

| 想做什么 | 操作 |
| --- | --- |
| 在两个项目间来回核对 | <kbd>h</kbd> 回到上一个项目的文档和阅读位置 |
| 找到暂停的工作 | 在总览左栏选择「暂停」，或在 <kbd>Ctrl+P</kbd> 搜「工作区」 |
| 核对出处 | 查找后看右栏命中行，<kbd>d</kbd> 展开路径，<kbd>o</kbd> 定位 |
| 翻出提到某个想法的实验 | 在思想宫殿按 <kbd>w</kbd>，选中原句后按 <kbd>l</kbd> 建立关系 |

## 安装与使用

Windows 独立窗口沿用 TT2020 Style E 与仿宋。Linux 使用当前终端的字体。默认黑曜金，浅色可用 `--theme vellum`，英文界面用 `--lang en`，无色模式用 `--no-color`。

<details>
<summary><strong>Windows 与 Linux 安装、数据目录和卸载</strong></summary>

- Windows 独立窗口在导航时直接读取快捷键，在搜索、录入和命令筛选时接收输入法文字。`q` 或 `Q` 退出。输入框里的字母保留原样。
- Windows 工作台单独加载 TT2020 Style E 和系统仿宋，按 Ctrl 加 + 或 - 改变字号，Ctrl+0 复原。用 `--window` 指定独立窗口，`--terminal` 留在当前终端。两种方式共用工作区和快捷键。
- Windows x64 运行解压后的 Olympus.exe。程序内嵌图标，快捷方式也可选用同目录的 olympus.ico。默认在程序所在的非系统固定盘保存数据。例如程序位于 E 盘，工作区就在 `E:\Pantheon\%USERNAME%\workspaces`。程序在系统盘或非固定盘时，会依次查找 E、D 盘的非系统固定卷。找不到时请指定数据目录。升级时若更换了程序盘符，可用 OLYMPUS_HOME 指向原库。
- Linux x64 解压后执行 `chmod +x olympus`，然后 `./olympus`。桌面图标可选用同目录的 olympus.png。在 Arch Linux 上可用 `install -Dm755 olympus "$HOME/.local/bin/olympus"`，再用完整路径或已在 PATH 中的 olympus 启动。需要 glibc、libgcc 和终端，定位文件需要 xdg-open。默认位置为 `${XDG_DATA_HOME:-~/.local/share}/pantheon/workspaces`。
- 通过进程环境变量 `OLYMPUS_HOME` 选择所有库的父目录。Windows 示例为 `$env:OLYMPUS_HOME='E:\ArchiveData\Pantheon\workspaces'`，Linux 示例为 `export OLYMPUS_HOME=/data/pantheon/workspaces`。见 [环境示例](config.example.env)。更换目录只切换数据位置，不自动搬迁原库。请选择个人可写、未同步、位于所有 Git 工作树之外的绝对目录。
- 每个工作区使用自己的 `olympus.sqlite`。无参数打开上次选中的非演示库，未记录时进入工作区选择。`--choose` 总是重新选择，`--classic` 使用原档案界面。CLI 省略工作区时使用 personal。demo 为显式只读演示，第一次运行自动生成。需要一份全新演示时，指定新的空目录并运行 `olympus --workspace demo init`。
- 卸载只需移除程序文件。Arch 手工安装时移除对应的 `~/.local/bin/olympus`。数据库、备份和原件全部保留。程序不改 shell 配置，不自启。

</details>

<details>
<summary><strong>本机文件索引</strong></summary>

在自己的工作区按 `F5` 浏览本机文件，按 `/` 搜索名称和路径，`Enter` 查看详情，`o` 定位到父目录。文件页按需读取，每页 128 项。启动进入总览。已有专题原件时，F5 默认列出精选文件，按 `a` 在精选与全部之间切换。在档案中按 `f` 只看这条档案的原件。

```sh
olympus --workspace sandbox init
olympus --workspace sandbox inventory add "/data/notes" "/data/papers"
olympus --workspace sandbox inventory stats
olympus --workspace sandbox inventory find "实验 2026" --limit 50
olympus --workspace sandbox inventory sources
olympus --workspace sandbox inventory refresh
olympus --workspace sandbox inventory recent
olympus --workspace sandbox inventory forget 1
```

把示例路径和来源编号替换为自己的选择。文件目录只记录名称、位置、大小与修改时间。按来源刷新，Ctrl+C 取消。`inventory projects "/data/projects"` 指定项目父目录。在工作台运行期间，可用 `inventory watch on` 开启已登记来源的变化检测，或 `inventory watch off` 关闭自动清点。添加的路径不会成为移动操作的授权范围。移除来源要确认，原件和旧备份保留。要索引正文或关联实验，另行登记具体资料目录。

</details>

<details>
<summary><strong>登记项目、正文检索与文件操作</strong></summary>

下面使用独立工作区 sandbox。请将示例路径换成准备登记的目录，示例采用本机已有的目录。

```sh
olympus --workspace sandbox init
olympus --workspace sandbox preview "/data/my-project"
olympus --workspace sandbox register "/data/my-project"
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

</details>

<details>
<summary><strong>备份、迁移与恢复</strong></summary>

升级前关闭旧版，保留原目录，将新版解压到新的程序目录。沿用原来的 `OLYMPUS_HOME`。工作台展示原库、备份位置、版本和空间用量。先选择只读查看，或核对后确认升级。命令行用 `upgrade` 预览，明确加 `--apply` 才会应用。程序检查空间、写锁和库结构，验证 `backups/before-v<原版本>-*.sqlite` 后在事务内迁移。失败时保留现场，检查磁盘空间和工作区权限。

用 `doctor` 检查完整性、外键与迁移版本。需要回退时，用原来的程序和升级前的快照恢复到新名称。另存升级后的库和新增记录，旧快照不包含后续工作。不要把升级后的数据库交给旧程序改写。

```sh
olympus --workspace sandbox doctor
olympus --workspace sandbox backup
olympus --workspace recovered restore "BACKUP_PATH"
olympus --workspace recovered roots
olympus --workspace recovered search "" --json
olympus --workspace sandbox export "type:award" --format json
```

backup 使用 SQLite 快照，返回工作区 backups 下的文件。将 BACKUP_PATH 换成该文件路径。恢复前校验数据库，恢复目标必须为新名称。恢复后检查设备绑定、观察目录和执行权限，旧交接凭证不再有效。先核对记录、索引根与原件位置，再决定是否扫描。备份包含敏感信息，不含库外原件，原件另行备份。不要在程序运行时只复制 sqlite 主文件。导出清单不包含原件、UUID、绝对路径和私密备注，个人清单还会隐藏标题。完整恢复必须使用备份。

查询支持 UTF-8 JSON，诊断写入标准错误。退出码 0 表示成功，2 为参数或操作条件不符，3 为空结果或记录不存在，4 为路径离线，5 为无权访问，6 为取消，7 为扫描部分失败，8 为数据库异常。明细见命令输出。

</details>

<details>
<summary><strong>从源码构建与测试</strong></summary>

需要稳定版 Rust、Cargo、系统 C 工具链。SQLite 随依赖编译。Windows MSVC 构建需要 Windows SDK 的 rc.exe，可在开发者 PowerShell 中构建。Windows GNU 目标使用 windres。若工具不在 PATH 中，设置 RC 指向资源编译器。在 Arch 可准备 rust、base-devel 和 Git。首次获取公开依赖需要网络，运行程序无需网络或 API 密钥。

```sh
cargo fetch --locked
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
cargo build --locked --offline --release
```

可设置 CARGO_HOME、RUSTUP_HOME、CARGO_TARGET_DIR、TEMP 和 TMP 指向非系统盘独立目录。Linux 使用 TMPDIR。默认构建产物为 target/release/olympus 或 olympus.exe。跨平台构建、合成验收和已知限制见 [测试记录](docs/TESTING.md)。

</details>

## 数据边界

本地查询无需网络或 API 密钥。Olympus 只处理获授权的目录，移动和改名需要单独预览与确认。备份覆盖数据库，原件请另行备份。

支持不超过 1 MiB 的 UTF-8 txt、md、rst、log、csv、tsv、org、tex 正文。中文按子串检索，英文缩写按 ASCII 忽略大小写。引用式查询支持明确的关键词、筛选器和部分中文获奖问题。档案命令里的 `i` 始终在工作区内检索。`I` 可在逐次确认后向可信的本机模型提问。模型、语言包、Git 和外部情报库按需自备。Olympus 不连接云端模型，不采集遥测。外部客户端可能使用远程模型，交接前请核对材料和客户端配置。

[隐私说明](PRIVACY.md)　/　[安全报告](SECURITY.md)　/　[扩展指南](docs/extensions.md)　/　[依赖清单](DEPENDENCIES.txt)　/　[更新记录](CHANGELOG.md)

<details>
<summary><strong>关于 P.A.N.T.H.E.O.N. 万神殿</strong></summary>

**Personal Archive and Network of Tools for Human Exploration, Organization and Navigation**

个人档案与工具网络，服务于人的探索、整理与知识导航。

**Preserve. Associate. Navigate. Think. Hypothesize. Experiment. Observe. Notice.**

保存、关联、探寻、思考、假设、实验、观察、发现。

</details>

---

Olympus 源码采用 [MIT](LICENSE) 许可证。第三方字体和图标沿用[各自的许可](LICENSE-OPTIONS.md)。

<p align="center"><sub>Built for one. Open to everyone.</sub></p>
