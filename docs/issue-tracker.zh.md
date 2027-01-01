# 用 GitHub Issue 和 PR 跟踪工作

[English](issue-tracker.md) | 中文

在 Velto 仓库的 GitHub Issue 中跟踪需求、缺陷和产品决策。Issue 记录目标、范围、关键决定和验收依据。拉取请求（PR）记录具体实现、测试和评审。

**Issue 和 PR 的内容一律使用英文。** 标题、正文、草稿、评论、评审总结、行内反馈、回复和关闭说明均适用。沿用[领域术语](domain.zh.md)。需要引用标识符、日志或诊断原文时保留原样，用英文解释。仓库内的 Markdown 文档继续维护中英文两版。

## 查找或创建 Issue

1. 修改代码、依赖或构建配置前，按功能、依赖或故障搜索开放和已关闭的 Issue。用户给出编号时，直接核对状态和范围。Issue 和 PR 共用编号，先确认查到的对象类型。
2. 仅复用目标或验收范围覆盖本次工作的开放 Issue。即使维护工作当次完成，也要在其中记录进展。
3. 已关闭的 Issue 仅供追溯，不重开、不追加评论。需要跟进时，复用适用的开放 Issue，找不到则新建。在开放 Issue 正文中引用原编号并说明关系，例如 `Follow-up to #123. The fix covers playback but leaves seek recovery unresolved.`
4. 如果没有合适的开放 Issue，请为以下工作创建 Issue，包括独立需求、需要复现或补充回归证据的缺陷，以及需要单独验收、协调或记录决策的工作。用户明确要求跟踪时按要求处理。

纯问答和只读查阅直接交付。例行维护没有适用的开放 Issue，也无需跟进或单独跟踪时，同样直接交付。常规文档审查、纠错和链接整理用审查报告交付。审查中发现的独立问题按上述条件判断是否跟踪。

## 选择一个类型标签

标题直接写问题或目标。根据当前主要交付物选择一个类型。分诊完成后，每条 Issue 保留一个类型标签和一个[分诊状态标签](triage-labels.zh.md)，其他适用标签照常保留。

| 类型 | 使用场景 | 正文要点 |
| --- | --- | --- |
| `bug` | 实际行为与预期不一致。 | 复现步骤、实际与预期结果、回归检查 |
| `enhancement` | 新增功能、改进、重构或集成已有明确交付目标。 | 目标、范围、依赖、验收条件 |
| `proposal` | 维护者尚未决定是否采纳改动。 | 问题、备选方案、取舍、待决定事项 |
| `exploration` | 通过调研、可行性验证或原型回答问题。 | 待验证问题、方法、证据、完成条件 |

待采纳的提案通常使用 `proposal` 和 `needs-triage`。探索的问题、方法和完成条件都明确，且代理可独立完成时，可标记为 `exploration` 和 `ready-for-agent`。

维护者采纳提案并确认范围后，可将仍开放的提案改为 `enhancement`，也可另开实施 Issue。另开时，先在仍开放的提案里记录决定并关联新 Issue，再按完成关闭提案。提案已关闭时，遵循上面的已关闭 Issue 跟进规则。

## 评审与交付

将 PR 与其覆盖的 Issue 关联，依照[待评审标记规则](triage-labels.zh.md)处理。在 PR 中说明改动、验证方法和遗留风险。交付前，在开放 Issue 中记录实际结果、已执行的检查、尚未验证的事项，并附上可用的 PR 检查或报告链接。

## 仓库与常用命令

使用已连接的 GitHub 工具或已登录的 `gh` 前，先用 `git remote -v` 核实 Velto 的目标仓库。无法确认目标或连接不可用时，说明限制，在回复中保留英文草稿。不猜测目标仓库，也不另建本地跟踪系统。获得授权后再发布。

在 PowerShell 中，把 `$repo` 设为核实过的 `OWNER/REPOSITORY`，把 `$number` 设为已确认的 Issue 编号。显式传入 `--repo`。多行正文或评论须先将英文内容存为 UTF-8 文件，把文件路径赋给 `$body`，再用 `--body-file $body` 传入，以保留换行。

查找相关工作时覆盖所有状态，列出待分诊队列时只查开放 Issue。[`gh issue list`](https://cli.github.com/manual/gh_issue_list) 默认最多返回 30 条结果。若达到上限，先缩小搜索范围或调高 `--limit`，再判断是否有匹配的工单。

```powershell
gh issue list --repo $repo --state all --search "playback" --json number,title,body,state,labels,url
gh issue list --repo $repo --state open --label needs-triage
gh issue view $number --repo $repo --json number,title,body,labels,comments,state,url
```

| 操作 | 命令 |
| --- | --- |
| 创建缺陷报告 | `gh issue create --repo $repo --title "Playback stops after seeking" --body-file $body --label bug --label needs-triage` |
| 追加进展 | `gh issue comment $number --repo $repo --body-file $body` |
| 切换状态 | `gh issue edit $number --repo $repo --remove-label needs-triage --add-label needs-info` |
| 记录完成结果后[关闭](https://cli.github.com/manual/gh_issue_close) | `gh issue close $number --repo $repo --reason completed` |
| 记录 `wontfix` 决定后关闭 | `gh issue close $number --repo $repo --reason "not planned"` |

技能指令中的“发布到任务跟踪器”指在已核实的仓库创建 Issue。“获取相关工单”指读取对应 Issue 的正文、标签和评论。如果用户级 `triage` 技能可用，请使用该技能分诊，并按本仓库的映射设置标签。
