# 在受管工程中协作

[English](collaboration.md) | 中文

在 Windows x64 上，两个本地 MCP 客户端可以和桌面端一起使用同一个受管会话。会话管理器（Manager）负责查找当前 Windows 账户下的会话。每个工程都有独立的引擎、修订号和历史记录。[普通固定端口模式](guide.zh.md)沿用自己的权限和选择规则。

本例中，客户端 A 新建工程并预览增益调整。客户端 B 提议修改同一条轨道的声像。你在桌面端审核后，A 提交增益调整，B 再检查能否单独撤销声像调整。

## 1. 预先授权新建工程或选择已有工程

在 MCP 宿主中配置两个常驻的标准输入输出进程，均使用同一构建版本的 `velto.exe` 的绝对路径。[Windows 启动脚本](../tools/Start-Velto.ps1)会将它安装到 `target\use` 下。选一个已有的本机目录，只允许 A 在其中新建文件。

| 客户端 | 启动参数 |
| --- | --- |
| A | `["mcp","--manager","--allow-create-in","C:\\Music\\Drafts"]` |
| B | `["mcp","--manager"]` |

可多次传入 `--allow-create-in`，指定更多目录的绝对路径。MCP 调用无法增加授权目录。请使用能妥善保管凭据的宿主，确保凭据不会进入请求和响应日志、对话记录或广播。切勿将凭据写进工程、显示名称、提案或共享示例。

下文的 JSON 行是 `tools/call` 参数。每次发送一条，从工具返回的文本中读取 Velto 的 JSON 回复。先检查 `ok`，成功后再读取 `result`。失败时查看 `code` 和 `error`。

**新建工程。** 在 A 中选一个尚未使用的 `.veltopack` 绝对路径，确保父目录解析后位于授权目录内。目标已存在时，`create: true` 会失败。无论新建还是打开工程，MCP 都拒绝接收 `settings` 和 `media_dirs`。如需指定这些路径，请使用本机 CLI。

本例中 A 在新建无界面会话时显式申领所有者凭据。

```json
{"name":"open_session","arguments":{"project":"C:\\Music\\Drafts\\Duo.veltopack","desktop":false,"create":true,"claim_owner":true}}
```

核对 `result.project`、`result.session_id` 和 `reused: false`。只有显式申领并成功独占新建文件时，才会在 `result.credential` 中返回所有者的持久凭据，且只返回一次。本例中，管理器向新引擎传入 `--create` 和 `--claim-owner`。常规新建、打开已有文件或复用会话都不会发放所有者凭据。若未收到回复，请用 `list_sessions` 核对会话并通过桌面端授权。重试无法找回凭据。

**已有工程。** 请用工程包副本练习，先关闭正在编辑该副本的普通会话。向 `open_session` 传入副本的绝对路径和 `desktop: true`，或用 `list_sessions` 查找已有会话。管理器会分配端口。在**设置 → 会话**中核对外层工程包路径，选择**复制会话 ID**。

```json
{"name":"open_session","arguments":{"project":"C:\\Music\\Drafts\\Duo.veltopack","desktop":true}}
```

## 2. 绑定两个客户端并打开桌面端

在两个客户端中分别用 `{}` 调用 `list_sessions`。在 `result.sessions` 中核对完整路径，将 `SESSION` 替换成对应行的 `session_id`。保持各自的桥接进程运行。每个进程为绑定的每个会话保留一个套接字。即使只打开了一个工程，通过桥接进程调用工程操作也要带上 `session_id`。

1. 在 A 中调用 `bind_session`，传入 `session_id`、非空显示名称 `actor`（如 `Producer`）和新建时私下收到的 `credential`。确认返回 `role: "owner"`。打开会话后仍需绑定 A。对于已有工程，使用 A 保存的凭据，或省略凭据以新的查看者身份加入，再请桌面端授权。
2. 在 B 中绑定时省略凭据，妥善保存新发的凭据。绑定或调整权限后刷新 `tools/list`。用 `show_session` 打开桌面窗口或将其切到前台。

```jsonl
{"name":"bind_session","arguments":{"session_id":"SESSION","actor":"Keys arranger"}}
{"name":"show_session","arguments":{"session_id":"SESSION"}}
{"name":"list_participants","arguments":{"session_id":"SESSION"}}
```

核对两次绑定回复中的 `session_id` 和规范化的 `project` 路径，确认这两个字段与 `list_participants` 结果顶层及 `participants` 各行中的值一致。请始终核对外层工程包路径。顶层 `client_id` 标识调用方。每行代表一条当前连接，已验证的桌面端连接后也会列在其中。

| 字段 | 用法 |
| --- | --- |
| `actor` | 显示名称。可以重名，重连时也可以换名。 |
| `actor_id` | 授权、署名和撤销时使用的稳定身份标识。申请权限时提供这个 ID。 |
| `client_id` | 跟随时用于指定某条连接。使用相同凭据的两条连接共享身份和授权，各自有不同的客户端 ID。 |
| `role`、`tracks`、`capabilities` | 当前生效的权限。编辑前请再次核对。 |
| `following`、`following_client_id` | 是否正在跟随其他连接，以及跟随的目标。 |

每次不带凭据绑定都会新建一个查看者身份，并返回由 64 个小写十六进制字符组成的随机凭据。带凭据绑定时，引擎会验证凭据，恢复该身份**当前的授权**，不会再次返回凭据。凭据无效或已被撤权时，绑定失败。仅凭显示名称或上述两个公开 ID 都无法证明身份。

## 3. 授权并跟随选择

在**设置 → 会话**中刷新参与者，核对 B 的 `actor_id`。选择**编辑权限 → 贡献者 → 指定轨道**，只勾选 `keys`，然后应用权限。使用已有工程时，也请给 A 所需的权限。轨道 ID 如有不同，请以 `get` 返回的实际 ID 为准。如果 A 拥有全工程的 `manage` 和准备授予的各项能力，也可以这样为 B 授权。

```json
{"name":"set_participant","arguments":{"session_id":"SESSION","actor_id":"B_ACTOR_ID","role":"contributor","tracks":["keys"]}}
```

| 角色 | 默认能力 |
| --- | --- |
| `owner` | `edit`、`structure`、`propose`、`review`、`manage`、`files`、`plugins`、`devices`、`transport`、`undo` |
| `editor` | `edit`、`structure`、`propose`、`review`、`undo` |
| `contributor` | `edit`、`propose`、`undo` |
| `reviewer` | `propose`、`review` |
| `viewer` | 可读取工程，没有表中列出的任何能力。 |
| `revoked` | 无权访问工程。已有连接失去访问权限，撤权期间无法用该凭据绑定。 |

每次授权都会替换该身份所有连接的原有授权。省略 `capabilities` 时使用角色默认能力。显式列表只能缩小范围。例如，在 B 的授权中加上 `"capabilities":["propose"]`，B 就能提交提案，但不能直接编辑或撤销。`"capabilities":[]` 会移除全部能力。继续本例前请恢复角色默认能力。

**贡献者必须明确指定至少一个轨道 ID。** 对其他角色，省略 `tracks` 或传入 `[]` 表示全工程范围。要限制操作范围，请列出互不重复的现有轨道 ID。参与者仍可读取工程中的其他内容。引擎会检查直接命令和批量操作中的每项编辑。修改共享音型时，授权范围必须覆盖所有使用该音型的轨道。删除最后一条获准操作的轨道后，该身份会降为查看者。重建轨道不会恢复授权。

添加轨道除了需要 `edit` 能力，还要求全工程范围和 `structure` 能力。授权需要全工程的 `manage` 能力，且只能授予自己拥有的能力。要撤销访问权限，请调用 `set_participant`，传入原来的 `actor_id` 和 `role: "revoked"`。桌面端通过私有管道验证身份，`actor_id` 为 `desktop`，初始角色是所有者。你也可以限制或撤销桌面端的权限。请至少保留一名拥有全工程 `manage` 能力的所有者。

即使是所有者，操作文件、插件、设备或控制播放时也必须满足本机的独立要求。外部素材目录授权、单独审批、设备归属和仅限桌面端的操作限制仍然有效。管理工程包内自行生成的素材无需额外通过 CLI 授权目录。

每条连接起初都独立选择。在 B 中传入 A 的 `client_id` 即可跟随 A，省略 `client_id` 则跟随已验证的桌面端。最后一条调用用于停止跟随。

```jsonl
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":true,"client_id":"A_CLIENT_ID"}}
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":true}}
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":false}}
```

跟随时可以查看目标的选择和焦点，但不能控制对方的窗口，也不会获得额外权限或改变修订号。自己成功调用 `select`、目标断开连接或被撤权时，跟随结束。引擎会拒绝跟随自己或形成循环的请求。

## 4. 用 A 预览，审核 B 的提案

两个客户端都要调用 `get`，检查 `result.document.file` 和 `result.document.error`。如有错误，请等工程修复后重新读取。将下例中的 `7` 替换为双方读到的同一个当前修订号 `result.revision`。新工程中 `keys` 轨道的初始增益为 −9 dB。增益使用以 dB 为单位的绝对值，声像范围为 −1 到 1。

**A** 预览增益调整并保留 `result.base`，等审核完成后再提交。

```json
{"name":"merge_transaction","arguments":{"session_id":"SESSION","revision":7,"preview":true,"edits":[{"op":"set_track","track":"keys","gain":-8}]}}
```

**B** 提议将声像稍微右移。预览和提交提案都不会改动工程。

```json
{"name":"propose_transaction","arguments":{"session_id":"SESSION","revision":7,"title":"Pan keys slightly right","edits":[{"op":"set_track","track":"keys","pan":0.2}]}}
```

**在桌面端**打开**提案**，刷新列表并选择**审阅提案**。核对作者，确认差异中只改动了声像。选择**接受提案**，继续本例。有审核权限的参与者也可以使用以下调用，填入实际提案 ID 和当前修订号。

```jsonl
{"name":"list_proposals","arguments":{"session_id":"SESSION"}}
{"name":"resolve_proposal","arguments":{"session_id":"SESSION","revision":7,"proposal_id":"PROPOSAL_ID","accept":true}}
```

在 `result.proposals` 中分别检查 `stale`、`can_accept` 和 `can_reject`。审核者需要具备 `review` 能力，授权范围也要覆盖提案中的修改。接受时，引擎会复查作者的 `propose` 能力和授权范围，以及工程、修订号、源文本、预览结果和差异。即使作者离线，引擎也能通过 `actor_id` 核验权限。即使 `stale` 为假，作者被撤权后也可能无法接受提案。

接受提案会提交一笔署名为 B 的事务。拒绝提案（`accept: false`）会移除提案，不增加工程撤销步骤。重启后仍可能看到已保存的提案，但只能接受当前会话中仍有效的提案。提案过期后，如有权拒绝，请先拒绝，再读取最新工程并重新提交。

## 5. 合并 A 的独立修改

在 A 中将 `BASE` 替换成预览返回的 `result.base`。即使接受 B 的提案后修订号已经变化，也要保留**预览时的原修订号**和**完全相同的编辑内容及顺序**。

```json
{"name":"merge_transaction","arguments":{"session_id":"SESSION","revision":7,"base":"BASE","edits":[{"op":"set_track","track":"keys","gain":-8}]}}
```

重新读取轨道。若预览后只改过声像，此时增益应为 −8 dB，声像仍为 0.2。普通 `transaction` 要求使用当前修订号。

合并用的 `base` 绑定到特定身份、会话和本次打开的工程，提交成功后即失效。对于支持的编辑，引擎可以凭稳定标识区分各个参数、片段、音符和曲线对象。共享来源、关联对象、路由或时间设置仍可能让两次修改相互依赖。若有不支持或无法明确定位的编辑，整批操作可能都要求修订号保持不变。若 `base` 过期或任一依赖项冲突，引擎会返回 `conflict`，整批修改都不会应用。请重新读取并预览。

## 6. 撤销 B 的修改并保留 A 的工作

在 B 中调用 `list_changes`。在 `result.changes` 中根据 `actor`（B 的稳定身份标识 `actor_id`）、`objects` 和 `parameters` 找到声像调整对应的事务。查看 `dependencies` 中较早的相关事务和 `blocked_by` 中较晚的相关事务。请根据当前调用者的 `can_undo` 和 `blocked_reason` 判断能否撤销。仅凭 `blocked_by` 为空无法确认权限。

如果可以撤销，请使用该行的 `transaction_id`，并将 `9` 替换为列表返回的**当前修订号** `result.revision`。省略 `actor` 时默认撤销自己的修改。

```json
{"name":"undo_change","arguments":{"session_id":"SESSION","revision":9,"transaction_id":"PAN_TRANSACTION_ID"}}
```

检查声像是否恢复原值，增益是否仍为 −8 dB。选择性撤销会记为一次新编辑。在桌面端选择**选择性撤销 → 撤销这次修改**即可针对选中记录操作。通过 API 撤销其他作者的修改时，传入该行的 `actor`，调用者还需要 `manage` 能力。引擎会复查 `undo`、`edit`、当前授权范围以及恢复受影响对象所需的其他权限。

近期历史除了混音参数，还可以包含音符、片段位置和曲线点。若后来又修改了同一声像参数、对象身份无法确定，或撤销后工程会失效，整笔事务都可能无法撤销。恢复插件或媒体声明需要已验证的桌面端和相应权限。旧记录可能过期，外部保存也可能中断历史。手动修正前请先检查最新工程。全局撤销可能会撤销其他人最近的修改。

## 7. 保存、重连和关闭

- **[保存工程包](project-packages.zh.md)。** 请先提交想保留的源文本草稿。编辑会更新工作副本。分享或关闭前，在有权限的桌面端选择**文件 → 保存当前工程包**并确认。关闭窗口不会回写工程包。存在未保存的修改时无法关闭会话。
- **重连。** 调用 `unbind_session` 并传入 `session_id` 可释放桥接进程中的一条连接。其他工程仍保持绑定。断线后，用 `list_sessions` 找到当前会话并核对路径。用保存的凭据绑定，改用新的 `client_id`。授权保存在本机，与工程路径和身份关联。只有临时 ID 的工程在重启后无法继承授权。如果无法确定某次写入是否成功，重试前请先核对工程和历史。
- **为所有人关闭会话。** 结束正在进行的工作，关闭桌面窗口，断开各客户端，再调用 `close_session` 并传入 `session_id`。若返回 `busy`，请检查会话列表中的 `desktop`、`participants` 和 `active`。没有强制关闭选项。

## 其他连接方式

**CLI。** 用 `velto manage list_sessions` 查看 `result.sessions`。每行都包含 `session_id`、`project`、`port`、`pid`、`build` 和 `desktop`。需要常驻客户端时，运行 `velto session --manager`，每行发送一个 JSON 对象。将工具名称作为 `op` 的值，其他参数与它放在同一层。例如，绑定后发送 `{"op":"list_participants","session_id":"SESSION"}`。

**本机会话管理器。** 使用 `velto manage open_session`，或向同一构建版本的 `velto-engine.exe --manage` 发送一行 JSON。请将 `project` 设为 `.veltopack` 绝对路径，并提供布尔值 `desktop`。默认 `create: false` 打开已有工程包，`create: true` 只新建工程包。在 `settings` 和 `media_dirs` 中使用本机设置文件和获准访问的媒体目录的绝对路径。媒体目录列表不同或明确指定不同的设置文件时，无法复用会话。用 `show_session` 返回正在运行的窗口。

**直连 WebSocket。** 使用已核对的会话行中的端口连接 `ws://127.0.0.1:PORT/v1`。发送凭据前，在同一个套接字上发送 `{"op":"describe"}`，核对 `result.session_id` 和 `result.project` 是否均与会话行一致。如有不符，请停止。受管 CLI 和 MCP 桥在带凭据绑定时会执行这项检查。发送 `bind_session` 时带上会话 ID，随后直发引擎的请求省略路由字段 `session_id`。 在 Windows 上，CLI 和 MCP 桥还会在每次受管绑定前核对已建立的回环连接两端及管理器所列的服务端进程 ID。
