# 用 MCP 整理档案

Olympus 负责保存材料与审核修改。外部客户端负责对话。使用本地搜索、浏览和归档时无需安装模型。

## 接入 Codex

先用一个单独的工作区和合成材料试跑。以下示例在解压后的 Windows 发行目录执行。

```powershell
.\Olympus.exe --workspace sandbox init
.\Olympus.exe --workspace sandbox --window
```

另开 PowerShell 7 窗口，在发行目录运行以下命令。第一条仅检查客户端配置。第二条打开只读的 Codex 会话，关闭命令执行、子代理与网页搜索。仅本次连接使用这些选项，不改全局配置。

```powershell
pwsh -NoProfile -File .\scripts\connect.ps1 -Workspace sandbox -Check
pwsh -NoProfile -File .\scripts\connect.ps1 -Workspace sandbox
```

在 Linux 或其他客户端里，选择 [MCP 标准输入输出](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)，把程序填为解压出的 `olympus` 或 `Olympus.exe` 的绝对路径，参数依次为 `--workspace`、`sandbox`、`mcp`。如已设置 `OLYMPUS_HOME`，让两个进程使用同一个目录。请从空目录启动受信任的客户端，避免让它顺带读取其他项目文件。

## 从第一组文件开始

1. 在 Olympus 已登记的文件目录里按 `F5`，用 `/` 搜文件。也可以用 `F6` 查看新近变化。按 `m` 标记或取消标记，最多选 25 份。按 `g`，检查名称和字节数。可以只选一份。
2. 选单个 UTF-8 文本时，可另选“预览文本摘录”。只读不超过 1 MiB 的文件，取前 2048 个字符，合并空白。默认选项只列文件名和大小。
3. 按右方向键选择确认，再按 Enter。批准后 15 分钟内，连接该库的 MCP 客户端可领取一次。Esc 或直接 Enter 取消。
4. 在客户端提出任务。例如“领取我刚刚批准的材料。为它们拟一个专题名，作为一条分类建议交回 Olympus。”
5. 在 Olympus 再按 `g`，选待审核项目。核对来源、操作和新值，再选择采纳或放弃。新档案按 `f` 浏览原件，`o` 定位目录。流程不移动或重命名文件。

对已有档案，选中记录按 `g`，先开启逐次询问，再按 `g` 选择标题和核实字段，或撤回权限。已归入专题的文件要先在所属档案开启逐次询问，再按 `f` 浏览。多份档案共用同一原件时，任一档案保持本地都会阻止交接。已有且仅有一份可用的已索引正文时，可以另选摘录。专栏、私密标记和演示库不会加入交接。

## 接口

| 工具 | 输入和结果 |
| --- | --- |
| `olympus_collect` | 可选 `query`、`limit`，过滤已批准材料。默认 10 条，上限 25 条。返回 `materials`，每项含 `ticket`、`source`、`content` |
| `olympus_propose` | 提交本次会话领取的 `ticket`、`action` 和 `value`，成功返回 `queued`。每张票接受一条建议 |

档案可用 `tag`、`alias`、`note` 或 `link`。关联时用 `to` 填同一会话中领取的另一条档案票据。笔记以待核实证据保存。文件使用 `classify` 新建档案，或用 `attach` 和 `to` 关联已有档案。`classify` 另需 `category`，可选 `study`、`book`、`reading`、`exhibit`、`map`、`note` 或 `idea`。多份文件共用一张票。归档理由填写在 `attach` 的 `value` 中。

可以在本地终端管理同一队列。以下命令的编号、票据需替换为工作区中的实际值。

```sh
olympus --workspace sandbox harness share file 1,2
olympus --workspace sandbox harness share excerpt 3
olympus --workspace sandbox harness list
olympus --workspace sandbox harness review TICKET
olympus --workspace sandbox harness revoke TICKET
```

`share record` 和 `share text` 接受档案 UUID。终端授权和采纳均需交互确认。客户端不能通过 MCP 批准材料、采纳建议、传入原件路径或执行程序。

## 隐私

仅启动客户端时，交接队列为空便无材料可取。标准输入输出连接不验证客户端身份，同一系统账户下请只向受信任的本地进程开放工作区。外部客户端有自己的模型、联网、文件访问和日志设置，可能把材料发到远程服务。请逐条核对预览。刚领取的内容不能通过 Olympus 收回。关闭客户端后未提交的票据不可换会话继续使用，需在队列中撤回后重新申请。恢复备份会清空交接队列。
