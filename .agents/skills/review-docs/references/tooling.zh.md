# 文档审查工具

[English](tooling.md) | 中文

[文档审查技能](../SKILL.zh.md)通过本地命令行工具保存初始状态、检查链接和跟踪依据。审查者负责核实事实和责任，另由未参与编辑的审查者独立复核最终文本。

## 准备工作树

准备 Git、PowerShell 7、Node.js 22.13 或更新版本以及 npm。在工作树根目录按锁文件安装一次依赖。工具的 `package.json` 或 `package-lock.json` 变动后重新安装。最后一条命令运行工具自身的测试。

```powershell
$tool = './.agents/skills/review-docs/scripts/check-docs.ps1'
pwsh -NoProfile -File $tool -InstallDependencies
pwsh -NoProfile -File $tool -Test
```

依赖、缓存、会话和测试数据保存在 `tmp/review-docs/`。安装后常规检查离线运行。脚本从自身位置定位工作树。在其他目录运行时，请传入脚本绝对路径。命令行的文件路径参数以调用方当前目录为基准。[双语检查工具](../../../../AGENTS.zh.md)使用单独的 Python 环境。

## 初始化和检查

在编辑前初始化。重复使用 `--scope` 分别指定中英文文件，也可指定包含两版的目录，省略该选项则审查整个工作树。每条路径都要匹配清单中的文档，选中的文档中至少有一份需要内容审查。

`init` 保存初始 Git 状态和差异。`baseline.json` 中的 `snapshots` 按路径保存审查范围内当时存在的各份文档，内容为经 Base64 编码的工作区文件，包含未提交的修改。默认比较基点为初始 HEAD，首次提交前为 `null`。单纯新增空提交不会改变默认基点。显式指定的 `--base` 必须能解析为提交。若它改指其他提交或无法再解析，需新建会话。

```powershell
$init = pwsh -NoProfile -File $tool init --scope docs/guide.md --scope docs/guide.zh.md | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw $init.error }
$session = $init.sessionPath
pwsh -NoProfile -File $tool check --session $session --record
pwsh -NoProfile -File $tool report --session $session
```

另行运行 `python tools/doc_sync.py --list`。允许编辑时，由模型结合上下文翻译改动章节，核对两版后运行 `python tools/doc_sync.py --write docs/guide.md` 记录这一对文档。用 `python tools/doc_sync.py` 检查全部文档对。仅检查时跳过翻译和 `--write`。`init`、`check --record` 等会话命令仍会将审查数据写入 `tmp/review-docs/`。

## 记录实际分工和结论

按[分工约定](delegation.zh.md)填写实际执行者、模型和推理强度。下例安排一名审查者对照命令定义核查两版 `set_tempo` 说明。请按实际工作调整示例。分工记录本身无法证明代理确实运行或阅读了文件。

```json
{
  "schemaVersion": 1,
  "type": "assignment",
  "actor": "guide-reviewer",
  "scope": ["docs/guide.md", "docs/guide.zh.md"],
  "evidence": [{"path": "engine/src/api.rs", "reference": "Command::SetTempo arguments"}],
  "role": "reviewer",
  "execution": {"model": "gpt-6.3-astra", "effort": "medium", "forkTurns": "none"}
}
```

执行下方的 `record` 前，在 `tmp/review-docs/review-input.json` 中保存一个 UTF-8 编码的 JSON 对象。每次追加成功后，再对下一条事件重复此操作。分别记录内容审查与独立复审。编辑后重新检查，所有工作收齐后再要求严格报告。

```powershell
$inputPath = Join-Path (Get-Location) 'tmp/review-docs/review-input.json'
pwsh -NoProfile -File $tool record --session $session --input $inputPath
pwsh -NoProfile -File $tool check --session $session --record
pwsh -NoProfile -File $tool report --session $session --require-complete
```

- 每次调用 `record` 都要提供值为 1 的 `schemaVersion`、`type`、具名的 `actor` 和非空 `scope`。范围列出会话内具体文档的仓库相对路径。`evidence` 至少包含一项，每项提供已有文件的 `path` 和具体的 `reference`。依据路径从工作树根目录解析，不能使用顶层 `tmp/`、`target/` 和 `node_modules/` 下的文件。工具采集当前 `hash`，并核对调用方提供的值。
- `assignment` 和 `delegation` 需要 `role`（`editor`、`reviewer`、`independent_reviewer` 或 `links`）以及示例中的 `execution`。`execution` 中可选的 `availableModels` 和 `availableEfforts` 数组须分别包含实际值，可选的 `requestedModel` 和 `requestedEffort` 须与实际值一致。所有角色均使用 `gpt-6.3-astra`，按难度选择推理强度。编辑者不能担任独立复审者。
- 提交 `content_review` 前，同一执行者须已有一条覆盖本次提交全部文件的 `reviewer` 分工或委派。`independent_review` 对 `independent_reviewer` 有相同要求。两类审查记录都不能结束委派。
- `return` 继承同一执行者最近一条覆盖本次全部回收文件的委派角色，只有本次列出的文件算作已回收。事实审查和独立复审的回收分别计入对应的审查覆盖范围。编辑和链接检查的回收均不计入这两类覆盖范围。
- 审查和回收记录提供 `result`（`no_findings`、`findings` 或 `unverified`）及 `findings` 数组。`no_findings` 要用空数组，`findings` 至少要有一项。每项须包含 `severity`（`constraint`、`suggestion` 或 `unverified`）和 `message`。可选的 `resolved` 为布尔值。报告对每个文件按执行者和审查类别分组，每组只列出最新有效的审查或回收记录中的全部发现。文件间结论不同时应分开记录。
- 手工 `exclusion` 要填写 `reason`。每份文档最近一次有效的排除决定作出后，须由决定者以外的人通过仍有效的 `independent_review` 或 `independent_reviewer` 的 `return` 逐篇确认。
- 依据变动后重新核查。若原结论仍成立，原审查者可追加 `reconfirmation`，将原审查或回收事件的 `id` 填入 `eventId`，并提供原事件完整范围、当前依据和 `reason`。保留冻结的 `baseline.json` 和只追加的 `events.jsonl` 事件链。

## 命令与结果

| 命令 | 用途 |
| --- | --- |
| `init [--scope path] [--base ref]` | 保存基线和阅读清单。 |
| `check --session id-or-path [--record]` | 检查当前文件。仅在指定 `--record` 时追加结果。 |
| `record --session id-or-path --input JSON` | 从文件读取、校验并追加一条事件。 |
| `report --session id-or-path [--require-complete]` | 汇总检查、审查覆盖、发现和排除项。 |

四个命令均支持 `--workspace`。标准输出为单个 JSON 响应，诊断写入标准错误。成功响应包含 `schemaVersion`、`command`、`session` 和 `sessionPath`。命令行错误响应包含 `error`。退出码 `0` 表示成功，`1` 表示检查失败或严格报告未完成，`2` 表示参数、依赖、会话或输入错误。

在 `check` 结果中，`discoveredDocuments` 统计清单中的所有条目，包括排除项。`parsedDocuments` 统计解析的文件。`checkedDocuments` 统计实际检查的来源文件，包括审查范围外链接到受审文档的文件。`report` 在 `mechanical.result` 中列出最近一次记录的检查结果。查看 `mechanical.status` 判断结果是否过期。

只有已记录的机械检查通过且仍有效，`complete` 才可能为真。`coverage` 中的每份文档都须经过内容审查或有有效的排除记录，两种情况都须独立确认。核对是否还有委派任务未交回。另行查看 `content.status` 和 `content.findings`。未核实的审查结论可能阻止审查完成。只要 `content.findings` 中还有未解决的 `constraint` 或 `unverified` 问题，审查就无法完成。仅出现在已被取代的旧审查记录中的问题，不再阻止该文件完成审查。如果只剩建议，审查仍可完成。

## 检查边界

[实现与测试](../scripts/)覆盖本地 Markdown 链接、GitHub 风格锚点、入链、技能结构、Git 差异中的空白字符和事件有效性。外部链接列为未验证。检查工具不会改写文档、运行文档中的命令、启动 Velto 或提交改动。

生成的 `.i18n.yaml` 记录和许可正文在 `exclusions` 中列出原因，无需内容快照或逐项确认。手写的 `SOURCES.md`、`ATTRIBUTION.md` 等来源说明仍要核实事实和链接。保留署名和许可措辞。
