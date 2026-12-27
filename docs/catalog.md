# Olympus 档案操作

命令行省略工作区时默认使用 `personal`。工作台可用 `--choose` 切换，或用 `--classic` 打开原档案布局。旧库先运行 `olympus --workspace NAME upgrade` 预览版本、备份位置和空间。确认后才运行 `olympus --workspace NAME upgrade --apply`。保留旧快照和升级后的新备份。

## 从空库登记到检索

以下示例适用于 PowerShell 7 和常见 Linux shell。在 Windows 上将 `olympus` 换成解压目录中的 `.\Olympus.exe`。首次练习使用独立空库 `lab-demo`，它与程序保留的 `demo` 库相互独立。示例中的竞赛、项目和材料均为虚构。

```sh
olympus --workspace lab-demo init
olympus --workspace lab-demo create '{"kind":"project","title":"星空追踪仪","status":"active"}'
olympus --workspace lab-demo create '{"kind":"award","title":"青年光学竞赛一等奖"}'
olympus --workspace lab-demo search "type:award" --json
```

把后续示例中的 `AWARD`、`PROJECT` 和 `FILE` 分别替换为奖项、项目和文件的 UUID。先用 register 和 scan 登记并扫描合成样例目录，通过文件名查找文件 UUID。手动关联前，没有文字的照片只能靠文件名或路径查找。

```sh
olympus --workspace lab-demo search "0002.png type:file" --json
olympus --workspace lab-demo attach '{"record_id":"AWARD","file_id":"FILE"}'
olympus --workspace lab-demo alias '{"record_id":"AWARD","alias":"星桥"}'
olympus --workspace lab-demo tag '{"record_id":"AWARD","tag":"光学"}'
olympus --workspace lab-demo evidence '{"record_id":"AWARD","field":"level","value":"国家级","file_id":"FILE","locator":"证书左上角","review_state":"verified"}'
olympus --workspace lab-demo evidence '{"record_id":"AWARD","field":"分工","value":"队友负责光路校准"}'
olympus --workspace lab-demo event '{"record_id":"AWARD","kind":"获奖","date_value":"2025"}'
olympus --workspace lab-demo link '{"from_id":"PROJECT","relation":"获得","to_id":"AWARD"}'
olympus --workspace lab-demo show AWARD
olympus --workspace lab-demo evidence-list AWARD
olympus --workspace lab-demo neighbors AWARD
```

`evidence` 带 `file_id` 时会一并关联附件。重复关联同一内容不会额外生成奖项。来源 `origin` 可填 `manual`、`ocr` 或 `model`，默认手录。后两项仅标记既有材料的来源。审核状态默认 `pending`，确认后用 `evidence '{"record_id":"AWARD","id":"EVIDENCE","review_state":"verified"}'`，其中 `EVIDENCE` 替换为 `evidence_id`。同一字段的不同值会并列显示。原件变更后，需重新核对标为 `stale` 的证据。

日期接受 `YYYY`、`YYYY-MM-DD` 和 `unknown`。省略日期时标为未知。事件可填入本档案的证据 ID 作为 `source_id`。仅有文件时间或文字中的年份不会命中 `year:`。可分别用事件记录论文投稿、送审、接收和发表。

## 四个视图和离线问答

```sh
olympus --workspace lab-demo search "星桥 type:award year:2025 tag:光学 status:active" --json
olympus --workspace lab-demo view tree "星桥"
olympus --workspace lab-demo view museum "星桥"
olympus --workspace lab-demo timeline "星桥"
olympus --workspace lab-demo view graph "星桥"
olympus --workspace lab-demo ask "我有哪些国奖" --json
olympus --workspace lab-demo ask "整理我去年所有国奖，列出缺少证明的项目"
```

检索词以空格分隔，条件同时生效。英文按 ASCII 忽略大小写。路径、标题、别名、标签、摘要、证据值和已提取文本支持子串检索。树中同一档案可出现在多个位置，展厅按主题与类型分组，时间线按事件展开。关系图以查询结果为中心，展开所有已确认的邻接记录。未确认的推荐关系只有在人工确认后才进入图中。

国奖清单从 `award` 档案筛选。支持按本地日历解释“去年”和“今年”。证据字段 `level` 或“级别”可记录“国家级”。未核实的线索、缺少附件和字段冲突分别列出。相同奖项的多份材料应关联到同一档案。不同档案不会自动合并。普通检索词也可用 `ask` 查证据和已提取文本的段落，段号从第一行非空文本起算。没有网络请求，也不执行材料中的命令。

正文索引支持按页查看。`text RECORD_ID --file FILE_ID` 可核对引用原文，`ask` 对不同页面分别列出首条匹配。识别材料的来源为 `pdf` 或 `ocr`，正文匹配始终待核实。手录证据与字段冲突单列。

## 恢复搁置实验

```sh
olympus --workspace lab-demo create '{"kind":"idea","title":"时间分辨测量","summary":"脉冲过窄，缺少高速示波器","status":"paused","prefix":"IDEA"}'
olympus --workspace lab-demo search "示波器"
olympus --workspace lab-demo create '{"kind":"experiment","title":"高速采样实验平台"}'
olympus --workspace lab-demo link '{"from_id":"IDEA","relation":"使用平台","to_id":"EXPERIMENT"}'
olympus --workspace lab-demo update '{"id":"IDEA","kind":"project","status":"active","number":108,"prefix":null,"version":"0.1.0"}'
```

将 `IDEA` 和 `EXPERIMENT` 换成实际档案 ID。转为项目后保留原 UUID。编号可省略，授予后不能更改或回收。临时前缀可用 `IDEA`、`EXP` 或 `PROTO`。状态可用 `incubating`、`planned`、`active`、`paused`、`completed` 和 `archived`。更新标题和归档只修改库内记录。状态变化会登记事件，按需附 `date_value`。给 tag 或 alias 添加 `"remove":true` 可移除对应标签或别名。

## 导出清单

```sh
olympus --workspace lab-demo export "type:award" --format json
olympus --workspace demo export "星桥" --format markdown
```

个人清单使用本次导出的临时序号，保留标准类型、状态、事件日期、证据审核数量、附件数量及清单内的已确认关联。清单省略标题、原件、路径、UUID、证据原文及私密备注，演示清单另含合成标题。恢复工作区时请使用备份，导出清单无法还原数据库。
