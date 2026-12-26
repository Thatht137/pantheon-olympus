# Olympus 验收

## 独立工作区

用全新工作区运行演示和测试。所有输入都由测试生成，包含中文路径、重复内容、合成证据和互相矛盾的日期。测试不需要私人配置。

## Windows 窗口

运行 `Olympus.exe --demo --window`，在中文输入环境中按 J 和 K，确认选中行移动并回到原位。按 / 输入 `qQ星桥`，检查大小写及汉字。按 Esc 返回，F5 查看合成附件，再按 Q 退出。另验收输入法候选、命令面板过滤、缩放和字体是否仅在当前进程内生效。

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
python3 scripts/benchmark.py "$CARGO_TARGET_DIR/release/olympus"
python3 scripts/package.py "$CARGO_TARGET_DIR/release/olympus" "$OUTPUT" linux-x64
python3 scripts/privacy.py "$CARGO_TARGET_DIR/release/olympus" "$OUTPUT"
```

terminal.py 仅用于 Linux 伪终端。Windows 使用 python、olympus.exe 和 windows-x64。OUTPUT 必须为单独的构建输出目录。打包前配置 rustc 路径映射，具体写法见 .github/workflows/verify.yml。打包程序检查源码清单和二进制，从白名单生成新 ZIP，再逐项读取成品核对。隐私测试把五个标记分别放入模拟私库的文件名、正文、笔记、缓存及独立文件索引，并验证演示库、输出、日志、清单和包内文件。Linux 同时检查四视图及工具页的演示终端输出。禁止把个人库当作测试输入。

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
