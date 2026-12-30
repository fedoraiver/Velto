# 在受管工程中协作

[English](collaboration.md) | 中文

在 Windows x64 上，会话管理器（Manager）查找当前 Windows 账户下的会话。同一台引擎管理工程包的共享版本，并为每个通过认证的参与者维护一份个人草稿。[普通固定端口模式](guide.zh.md)沿用原有的权限和选择规则。

本例中，A 调整增益，B 调整同一轨道的声像。桌面端审核通过 B 的提案后，A 提交增益修改，并保留已通过审核的声像调整。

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

核对 `result.project`、`result.session_id` 和 `reused: false`。只有显式申领并成功独占新建工程时，才会在 `result.credential` 中返回所有者的持久凭据。管理器向新引擎传入 `--create` 和 `--claim-owner`。请在收到凭据时立即将其存放在安全位置。若未收到回复，可用 `list_sessions` 确认会话是否存在。重试无法找回凭据。若已成功申领所有权，打开桌面端也无法取回这份权限。

**已有工程。** 请用工程包副本练习，先关闭正在编辑该副本的普通会话。向 `open_session` 传入副本的绝对路径和 `desktop: true`，或用 `list_sessions` 查找已有会话。管理器会分配端口。在**设置 → 会话**中核对外层工程包路径，选择**复制会话 ID**。

```json
{"name":"open_session","arguments":{"project":"C:\\Music\\Drafts\\Duo.veltopack","desktop":true}}
```

## 2. 绑定两个客户端并打开桌面端

在两个客户端中分别用 `{}` 调用 `list_sessions`。在 `result.sessions` 中核对完整路径，将 `SESSION` 替换成对应行的 `session_id`。保持各自的桥接进程运行。每个进程为绑定的每个会话保留一个套接字。即使只打开了一个工程，通过桥接进程调用工程操作也要带上 `session_id`。

1. 在 A 中调用 `bind_session`，传入 `session_id`、非空显示名称 `actor`（如 `Producer`）和新建时私下收到的 `credential`。确认返回 `role: "owner"`。打开会话后仍需绑定 A。对于已有工程，使用 A 保存的凭据，或省略凭据以新的查看者身份加入，再请具有全工程 `manage` 能力的参与者授权。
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

**由 A 申领所有权的新工程。** 在 A 中刷新 `list_participants`，等到 `actor_id` 为 `desktop` 的查看者出现，核对 B 的 `actor_id` 并替换下方的 `B_ACTOR_ID`。第一条调用允许 B 在 `keys` 轨道上工作。第二条只授予桌面端审核提案和保存工程包所需的全工程能力。授权仍由 A 独自管理。

```jsonl
{"name":"set_participant","arguments":{"session_id":"SESSION","actor_id":"B_ACTOR_ID","role":"contributor","tracks":["keys"]}}
{"name":"set_participant","arguments":{"session_id":"SESSION","actor_id":"desktop","role":"owner","tracks":[],"capabilities":["review","edit","files"]}}
```

**已有工程。** 更改权限前先核对已有授权。轨道 ID 以 `get` 的返回值为准。请有管理权限的参与者为各方授权，让 A 编辑增益、B 在 `keys` 轨道上参与创作、桌面端审核并保存。若桌面端具有相应的管理权限，可在**设置 → 会话 → 编辑权限 → 贡献者 → 指定轨道**中为 B 授权。

| 角色 | 默认能力 |
| --- | --- |
| `owner` | `edit`、`structure`、`propose`、`review`、`manage`、`files`、`plugins`、`devices`、`transport`、`undo` |
| `editor` | `edit`、`structure`、`propose`、`review`、`undo` |
| `contributor` | `edit`、`propose`、`undo` |
| `reviewer` | `propose`、`review` |
| `viewer` | 可读取工程，没有表中列出的任何能力。 |
| `revoked` | 无权访问工程。已有连接失去访问权限，撤权期间无法用该凭据绑定。 |

每次授权都会替换该身份所有连接的原有授权。省略 `capabilities` 时使用角色默认能力。显式列表只能缩小范围。例如，在 B 的授权中加上 `"capabilities":["propose"]`，B 就能提交提案，但不能直接编辑或撤销。`"capabilities":[]` 会移除全部能力。仅在 A 申领所有权的新工程中，才为桌面端使用上面显式列出的能力。请保留 B 的贡献者默认能力。对于已有工程，请保留审核、保存和管理所需的原有授权。

**贡献者必须明确指定至少一个轨道 ID。** 对其他角色，省略 `tracks` 或传入 `[]` 表示全工程范围。要限制操作范围，请列出互不重复的现有轨道 ID。参与者仍可读取工程中的其他内容。引擎会检查直接命令和批量操作中的每项编辑。修改共享音型时，授权范围必须覆盖所有使用该音型的轨道。删除最后一条获准操作的轨道后，该身份会降为查看者。重建轨道不会恢复授权。

添加轨道需要全工程的 `edit` 和 `structure` 能力。授权需要全工程的 `manage` 能力，且只能授予自己拥有的能力。要撤销访问权限，请调用 `set_participant`，传入原来的 `actor_id` 和 `role: "revoked"`。请至少保留一名拥有全工程 `manage` 能力的所有者。

桌面端通过私有管道验证身份，`actor_id` 为 `desktop`。首次接入时，如果已有具备全工程 `manage` 能力的所有者，即使该所有者离线，桌面端也会以查看者身份加入。否则，桌面端初始角色为所有者。重新连接时，桌面端沿用已保存的授权，包括权限限制或撤权状态。

即使是所有者，操作文件、插件、设备或控制播放时也必须满足本机的独立要求。外部素材目录授权、单独审批、设备归属和仅限桌面端的操作限制仍然有效。管理工程包内自行生成的素材无需额外通过 CLI 授权目录。

每条连接起初都独立选择。在 B 中传入 A 的 `client_id` 即可跟随 A，省略 `client_id` 则跟随已验证的桌面端。最后一条调用用于停止跟随。

```jsonl
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":true,"client_id":"A_CLIENT_ID"}}
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":true}}
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":false}}
```

跟随另一位参与者时，只能查看共享版本中已有轨道和片段的选择。同一身份的连接还可以查看所跟随窗口的视图详情。跟随不授予窗口控制权。成功执行 `select`、目标断线或撤权会解除对应跟随关系。不能跟随自己所在的连接，也不能循环跟随。

## 4. 分别编辑两份个人草稿

两个客户端分别调用 `get`，核对工程包路径和文档错误。以下每个示例的修订号都要替换为调用者当前的 `result.revision`。使用同一凭据的多个连接共用草稿和个人编辑历史，选区各自独立。`shared_snapshot` 只读取已发布文档，保留个人草稿。

在 A 中，把 `keys` 的增益从 −9 dB 调至 −8 dB。检查已保存的工程包，增益应仍为 −9 dB。

```jsonl
{"name":"set_track","arguments":{"session_id":"SESSION","revision":7,"track":"keys","gain":-8}}
{"name":"draft_status","arguments":{"session_id":"SESSION"}}
{"name":"shared_snapshot","arguments":{"session_id":"SESSION"}}
```

在 B 中，把声像稍向右移。此时 B 看到的增益仍是原值。使用 B 的最新修订号将草稿送审。

```jsonl
{"name":"set_track","arguments":{"session_id":"SESSION","revision":7,"track":"keys","pan":0.2}}
{"name":"submit_draft","arguments":{"session_id":"SESSION","revision":8,"title":"Pan keys slightly right"}}
```

## 5. 审核修改

贡献者需要通过提案发布。在**提案**中核对作者、工程和差异，确认只改了声像后再接受。有权限的审核者也可以使用自己的当前修订号和实际提案 ID 调用以下操作。

```jsonl
{"name":"list_proposals","arguments":{"session_id":"SESSION"}}
{"name":"resolve_proposal","arguments":{"session_id":"SESSION","revision":7,"proposal_id":"PROPOSAL_ID","accept":true}}
```

草稿提案固定本次送审的文本差异。接受前，引擎再次核对共享版本和双方当前权限，通过后发布这份差异。后续私有修改仍在个人草稿中。驳回不改写工程包。决定前请检查 `can_accept`、`can_reject` 和 `stale`。私有媒体和二进制改动不能作为文本差异送审。

## 6. 提交独立的增益修改

在 A 中比较 `draft_status` 返回的 `base_revision` 和 `shared_revision`。用个人视图的 `revision` 提交，再读取共享版本，确认增益为 −8 dB、声像为 0.2。

```jsonl
{"name":"draft_status","arguments":{"session_id":"SESSION"}}
{"name":"save_package","arguments":{"session_id":"SESSION","revision":8}}
{"name":"shared_snapshot","arguments":{"session_id":"SESSION"}}
```

替换工程包前，引擎会核对受影响的对象、当前权限范围和原包。若两人改了同一个音符，或无法确认依赖关系，整次提交都会失败。失败时保留草稿，请对照两个版本再调整。

## 7. 保留、丢弃或重连

- **[关闭工程](project-packages.zh.md)。** 先应用本地源码修改，再选择提交、保留、丢弃或取消。工程 ID 已持久化时，`keep_draft` 会在本机为同一工程包和身份保留草稿。`discard_draft` 会丢弃该身份各连接共用的个人草稿。两项操作都使用本人的当前 `revision`。普通撤销和重做只作用于本人草稿，不会自动发布反向修改。
- **重连。** 调用 `unbind_session` 并传入 `session_id` 可释放桥接进程中的一条连接。其他工程仍保持绑定。断线后，用 `list_sessions` 找到当前会话并核对路径。用保存的凭据绑定，改用新的 `client_id`。授权保存在本机，与工程路径和身份关联。只有临时 ID 的工程在重启后无法继承授权。如果无法确定某次写入是否成功，重试前请先核对工程和历史。
- **为所有人关闭会话。** 结束正在进行的工作，关闭桌面窗口，断开各客户端，再调用 `close_session` 并传入 `session_id`。若返回 `busy`，请检查会话列表中的 `desktop`、`participants` 和 `active`。没有强制关闭选项。

## 其他连接方式

**CLI。** 用 `velto manage list_sessions` 查看 `result.sessions`。每行都包含 `session_id`、`project`、`port`、`pid`、`build` 和 `desktop`。需要常驻客户端时，运行 `velto session --manager`，每行发送一个 JSON 对象。将工具名称作为 `op` 的值，其他参数与它放在同一层。例如，绑定后发送 `{"op":"list_participants","session_id":"SESSION"}`。

**本机会话管理器。** 使用 `velto manage open_session`，或向同一构建版本的 `velto-engine.exe --manage` 发送一行 JSON。请将 `project` 设为 `.veltopack` 绝对路径，并提供布尔值 `desktop`。默认 `create: false` 打开已有工程包，`create: true` 只新建工程包。在 `settings` 和 `media_dirs` 中使用本机设置文件和获准访问的媒体目录的绝对路径。媒体目录列表不同或明确指定不同的设置文件时，无法复用会话。用 `show_session` 返回正在运行的窗口。

**直连 WebSocket。** 使用已核对的会话行中的端口连接 `ws://127.0.0.1:PORT/v1`。发送凭据前，在同一个套接字上发送 `{"op":"describe"}`，核对 `result.session_id` 和 `result.project` 是否均与会话行一致。如有不符，请停止。发送 `bind_session` 时带上会话 ID，随后直发引擎的请求省略路由字段 `session_id`。受管 CLI 和 MCP 桥在带凭据绑定时会执行 `describe` 检查。在 Windows 上，它们还会在每次受管绑定前核对已建立的回环连接两端，并确认服务端进程 ID 与管理器所列的一致。
