# 工具与本机扩展

用 `F4` 进入或离开工具。左右键、Tab 和数字键选页，`/` 筛选，`Enter` 展开详情与来源，`r` 刷新。选择带档案的条目，按 `o` 打开，Esc 返回。原工作台的 `o` 仍用于定位文件。窄屏直接用数字键切换七页。

| 键 | 页面 | 数据与操作 |
| --- | --- | --- |
| 1 | 进程 | 每秒更新 CPU、驻留内存，保持行序。用 r 按 CPU 重排，按 / 搜名称或 PID。首次采样的 CPU 用横线表示 |
| 2 | Git | 登记项目的分支、最近提交与时间、修改数、未跟踪数 |
| 3 | 设备 | 处理器、总内存、可用内存、本地卷容量 |
| 4 | 重访 | 原始设想、搁置记录、观测、设备缺口及已关联平台 |
| 5 | 年鉴 | `[` 和 `]` 切换年份。日期未知、冲突与待复核项归入单独一组 |
| 6 | 情报 | Prometheus 快照。按 `p` 选择、更换或断开，搜索支持入学年份 |
| 7 | 文件 | F5 直达，按 / 查名称和路径，按 o 定位到父目录。按 m 标记，g 打开 [MCP 交接](harness.md) |

## 离线示例

```sh
olympus --demo monitor
olympus --demo git
olympus --demo devices
olympus --demo revisit "示波器"
olympus --demo yearbook 2025
olympus --demo yearbook 0
olympus --demo prometheus "星桥 传感 year:2027"
olympus --demo ask "我有哪些国奖"
```

演示库使用固定的合成采样、示例分支及虚构的导师库。其他工作区用当前平台接口。Windows 读取本地固定卷，Linux 读取本地根卷。CPU 以全机 100% 计算。进程名称、内存和使用率只留在当前视图中。设备页可手动刷新。普通进程只读。监控页另有本机受管任务，详情见[项目工具与任务](tui.md#项目工具与任务)。

项目选中后，在 Ctrl+P 里允许只读 Git 状态。总览、项目和工具页按授权读取。上次快照带采集时间，关闭权限后清除快照。单独运行 `olympus git` 会主动查询已登记的独立仓库。

Git 需要本机独立安装。Linux 使用 `/usr/bin/git`，Windows 从 Git for Windows 的标准 PATH 入口找到同安装下的 `mingw64/bin/git.exe`。仅查询登记时已有独立 `.git` 目录的工作树。分离工作树、共享对象库、Windows 目录联接等情况可能显示不可读。查询不拉取远程对象，不加载项目配置和钩子，不写回原索引。磁盘离线或工具缺失不会影响档案。

重访根据已确认关联显示候选平台。是否能复试需要人来核验，程序不会自动更改实验状态。年鉴按事件归年，档案数按 UUID 去重，事件数可高于档案数。离线问答 `ask` 支持年份、阶段、设备和一跳关联。四位数字单独输入按编号查找，按年份请写 `year:2025` 或 `2025年`。正文引用标明页码或非空段号。

## Prometheus

使用来源明确、已关闭的本地 SQLite 数据。只需首次准备快照时使用 Python 3.9 或更高版本及 SQLite 3.31 或更高版本。可先正常退出源程序，或使用其一致性备份。源文件旁若有未合并的事务文件，先由源程序完成处理。不要手动删除 WAL、SHM 或 journal。

```sh
python -I -B scripts/snapshot.py SOURCE.sqlite NEW_SNAPSHOT.sqlite
olympus --workspace sandbox prometheus "传感" --source ABSOLUTE_SNAPSHOT_PATH
olympus --workspace sandbox prometheus --source ABSOLUTE_SNAPSHOT_PATH --remember
olympus --workspace sandbox prometheus "year:2027"
olympus --workspace sandbox prometheus --forget
```

把示例参数换成实际文件，目标为已有私有目录中的新文件，放在所有工作树和索引根之外。脚本只复制检索所需的导师、学校、方向、招生和证据列，拒绝覆盖。快照仍可能含有个人信息。只读连接不会写回源库，也不会打开证据网址。时间取快照文件修改时间。更换数据需创建新快照。仅 `--remember` 或工作台内确认连接才会保留路径，断开保留快照文件。

## 识别正文

选择扫描过的 PNG、JPEG、BMP 或 PDF。按 `c` 选择附件与语言。在预览窗核对文字，按右方向键选中确认，再按 Enter 加入索引。按 Esc 放弃，识别中用 `x` 取消。按 `v` 查看已索引正文。需要重试时，先在 Ctrl+P 选择“清除识别索引”。

```sh
olympus --workspace sandbox extract RECORD_ID --language zh
olympus --workspace sandbox extract RECORD_ID --file FILE_ID --language auto --apply
olympus --workspace sandbox text RECORD_ID --file FILE_ID
olympus --workspace sandbox text RECORD_ID --file FILE_ID --clear
```

`--apply` 与 `--clear` 都需在交互终端核对并输入 YES。多个附件可用 `show RECORD_ID` 查看文件 ID。相同内容共用正文索引，清除时会显示涉及的档案数。原件、手录证据、旧备份均保留。识别结果只作为待核实文字，无法据此自动新增奖项或改写年份。

- Windows 通过系统 Windows PowerShell 5.1 调用本机 Windows.Media.Ocr。PDF 用系统组件逐页渲染后识别。需要相应系统 OCR 语言包，自动模式优先选择简体中文。英语材料可选 `en`。
- Linux 用 Poppler 提取 PDF 文本，对无正文页和图片使用 Tesseract。Arch 对应软件包为 `poppler`、`tesseract`、`tesseract-data-chi_sim`、`tesseract-data-eng`。默认从 `/usr/bin` 读取工具。使用自备工具时，`OLYMPUS_OCR_BIN` 必须是可信绝对目录。
- 单份上限 32 MiB、32 页、1 MiB 正文，识别限时 120 秒。Windows 另受系统图片尺寸上限约束。加密、破损、无字、缺语言包及超限文件保留原件。识别质量取决于字体、版面和语言。

## 本机问答

`i` 始终是离线证据检索。可选的 `I` 只连接自己启动的可信本机服务。需要支持 `/v1/chat/completions` 和 JSON Schema 输出的本地模型服务，例如离线启动的 llama.cpp。应用不安装模型，不启动服务。请核对服务自身的日志和网络配置。

1. 选中一条项目、论文、实验、奖项、灵感或发现档案，准备已人工核实、无冲突且未绑定附件的手录证据。有冲突的字段只在档案中保留。
2. 按 `I`，为此条档案开启逐次询问。填写本机已有模型名和端口，用空格隔开，默认端口 11434。模型名和端口仅在当前会话内复用。
3. 输入问题。预览中核对地址、模型、标题、问题与证据。按右方向键、Enter 发送一次。Esc 或默认回车取消。
4. 回答分为推断和已核实证据。按 `l` 回到档案。Ctrl+P 中可撤回权限。没有有效引用时不展示无依据的答案。

```sh
olympus --workspace sandbox access RECORD_ID request
olympus --workspace sandbox model RECORD_ID "探测器编号是多少" --name local-qa --port 8080
olympus --workspace sandbox model RECORD_ID "探测器编号是多少" --name local-qa --port 8080 --send
olympus --workspace sandbox access RECORD_ID local
```

不用 `--send` 只预览。只连接 127.0.0.1，不接收远程 URL、代理、重定向或 API 密钥。一次只处理一条档案，最多 32 条合格证据。权限、标题或证据变化后需重新预览。已发出的请求无法撤回，按 `x` 可停止等待。模型不具备 SQL、终端或文件工具，问答不会自动写入库。
