# Olympus 验收

## 独立工作区

用全新工作区运行演示和测试。所有输入都由测试生成，包含中文路径、重复内容、合成证据和互相矛盾的日期。测试不需要私人配置。

## Windows 窗口

运行 `Olympus.exe --demo --window`，在中文输入环境中按 J 和 K，确认选中行移动并回到原位。按 / 输入 `qQ星桥`，检查大小写及汉字。按 Esc 返回，F5 查看合成附件，再按 Q 退出。另验收输入法候选、命令面板过滤、缩放和字体是否仅在当前进程内生效。

在 Windows 100%、125%、150% 下分别检查六主题，比较相同文本、基线、图标与选中行。关闭鼠标捕获复走键盘路径，开启后用右键、滚轮和单击复走。组词中的 Enter 应只接受候选字。投递已提交的字符不能代替物理输入法验收。

## 工作现场

设置 `OLYMPUS_SNAPSHOT_DIR` 指向空输出目录后运行测试。对照 80×24、112×30、136×31、144×42、180×55 的九页快照。首页右下角并入活动流，底栏最多两组。再用合成库检查下列路径。

- 选第三份文档，记一条有来源的速记。重启后检索并回到原行。在速记上按 3 和 Enter 回到项目，检查指向第三份文档。Esc 逐层退回速记和搜索结果。关闭来源的速记不应提供跳转。
- 使用包含空行和 Windows 换行的中文长文件，正文与来源分别按 End、上方向键，检查能立即回退一行。切换分区后原阅读位置应保留。
- 连续三次打开同一项目的同一份文档，首页仅保留最新一行，历史保留三次。换到同名文件、换项目或在中间记录停点后分别显示。同名文档应能看清目录差异，回跳后检查完整路径。
- 记录停点后访问监控和帮助。重启并打开相同文档，预览再取消任务。复核工作目录后启动仅供测试的本机程序，检查重复启动、日志与停止。创建进程期间切到帮助并返回，打开另一份文档，确认启动完成时仍留在新位置。
- 用跨年同名成果和两份相同证书检查逐项核实、导出、撤销。查找同名赛事时核对两个年份和独立的材料行。核对原件目录和哈希。
- 在复测步骤中写“核对示波器型号和带宽”，不得将它当作新增设备。测试 0 台、设备清单和旧建议的重新检查。
- 对一个项目开启 Git，检查未授权仓库不出现分支，首次读取分支时不得提前给出变更数。
- 让新清单进入已授权的合成目录。核对带宽未知，追加尝试，复查旧记录和重复扫描。
- 为旧结构建立独立库，先运行 `upgrade`，再显式升级。验证备份、写锁、空间不足、迁移冲突和恢复后的授权。绝不让旧版写入新版库。

## 项目工作集

- 在 136×31 的窗口使用含 30 份文档的项目，同时显示 22 份文档。固定两个同名文档，换序后重启。检查常用顺序、当前文档和停点。切换另一项目后按 `h` 往返，核对长文阅读位置和版本更换。任务运行数保持不变。
- 用含空行的公示和两份同内容附件，核对命中行号与三个独立位置。快速切换，再撤回来源，确认旧预览不会覆盖新选择。
- 从暂停数进入项目和实验，排除已归档记录。检查 200 条分页边界。图书馆从同名前缀的相邻目录里只展开当前范围内的分支，Esc 恢复先前焦点。
- 在思想宫殿用全名和带数字的别名查找，排除编号前缀和正反向已有关系。取消关联不写入。用合成任务输出验证跳转、遮盖、滚动与书签。

## 本机文件

使用没有档案的合成工作区。添加多于 256 个文件，跨页查找仅末页有的文件，核对 Home、End、PageUp、PageDown、Enter、Esc 和 F5。文件名与正文使用不同的标记。文件目录只应匹配名称和路径。取消移除后保留索引，确认移除后原件仍在。

## 栏目与交接

在合成库建立专栏、专题和带日期的材料，验证多个标签不会重复计数。F5 中用 a 切换范围，跨页用 m 标记两份文件，在 g 菜单预览后直接按 Enter，确认队列为空。再明确授权一次，检查 MCP 仅能领取一份清单。审核前档案无变化。分别测试撤回、过期、原件变更和恢复备份。进程测试用合成采样交替改变 CPU 占用，确认筛选、行序和选择保持稳定，手动刷新才重排。

## 可复现命令

预先在独立目录获取依赖。设置 OLYMPUS_HOME、CARGO_TARGET_DIR 和临时目录，避免使用真实工作区。CI 只执行本地检查与打包，不上传构建产物。

```sh
cargo fetch --locked
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
cargo build --release --offline --locked
python3 scripts/terminal.py "$CARGO_TARGET_DIR/release/olympus"
python3 scripts/acropolis.py "$CARGO_TARGET_DIR/release/olympus"
python3 scripts/managed.py "$CARGO_TARGET_DIR/release/olympus"
python3 scripts/latency.py "$CARGO_TARGET_DIR/release/olympus" --samples 30
python3 scripts/benchmark.py "$CARGO_TARGET_DIR/release/olympus"
python3 scripts/package.py "$CARGO_TARGET_DIR/release/olympus" "$OUTPUT" linux-x64
python3 scripts/privacy.py "$CARGO_TARGET_DIR/release/olympus" "$OUTPUT"
```

terminal.py、acropolis.py 和 managed.py 用于 Linux 伪终端。managed.py 在临时项目执行由脚本自建的测试任务，临时目录需要执行权限。latency.py 建立 1 万档案和 10 万路径，分别记录首次、热启动、扫描并发、选择、检索、切视角与空闲采样。Windows 使用 `python scripts/latency.py .\Olympus.exe --samples 30`，需要能容纳 136×31 的桌面。首次运行不强制清空系统缓存。请在相同设备和电源模式下单独运行并保存 JSON。

Windows 使用 python、olympus.exe 和 windows-x64。OUTPUT 必须为单独的构建输出目录。打包前配置 rustc 路径映射，具体写法见 .github/workflows/verify.yml。打包程序检查源码清单和二进制，从白名单生成新 ZIP，再逐项读取成品核对。隐私测试把五个标记分别放入模拟私库的文件名、正文、笔记、缓存及独立文件索引，并验证演示库、输出、日志、清单和包内文件。Linux 同时检查四视图及工具页的演示终端输出。禁止把个人库当作测试输入。

## Linux 交叉构建 Windows 版

在 Linux 本地文件系统中工作。准备 x86_64-pc-windows-gnu 标准库、MinGW-w64 GCC 和 binutils。给 rustc 设置构建路径映射。将单元和命令行测试程序复制到隔离的 Windows 目录，设置 OLYMPUS_TEST_EXE 后执行。原生 cargo test 无需此变量。

```sh
export RC=x86_64-w64-mingw32-windres
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=rust-lld
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C link-self-contained=yes"
cargo clippy --target x86_64-pc-windows-gnu --offline --locked --all-targets -- -D warnings
cargo test --target x86_64-pc-windows-gnu --offline --locked --no-run
cargo build --target x86_64-pc-windows-gnu --release --locked --offline
```
