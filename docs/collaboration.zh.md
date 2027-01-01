# 在受管工程中协作

[English](collaboration.md) | 中文

在 Windows x64 上，会话管理器（Manager）查找当前 Windows 账户下的会话。同一台引擎管理已保存的工程包、共享工作区和独立草稿。[普通固定端口模式](guide.zh.md)沿用原有的权限和选择规则。

要共同编辑并按顺序撤销，请使用共享工作区。要单独尝试一种混音方案，可选择独立工作区。本例中，A 独立调整增益，B 提议修改同一轨道的声像。A 在保存前先把审核通过的声像调整合入草稿。

## 1. 预先授权新建工程或选择已有工程

在 MCP 宿主中配置两个常驻的标准输入输出进程，均使用同一构建版本的 `velto-cli.exe` 的绝对路径。[Windows 启动脚本](../tools/Start-Velto.ps1)会将它安装到 `target\use` 下。选一个已有的本机目录，只允许 A 在其中新建文件。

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

核对 `result.project`、`result.session_id` 和 `reused: false`。管理器向新引擎传入 `--create` 和 `--claim-owner`。只有在创建时明确申领所有权并成功独占创建工程包，才能从 `result.credential` 中获得所有者的持久凭据。收到凭据后请立即妥善保管。若未收到回复，可用 `list_sessions` 确认会话是否存在。重试无法找回凭据。若已成功申领所有权，打开桌面端也无法取回这份权限。

**已有工程。** 请用工程包副本练习，先关闭正在编辑该副本的普通会话。向 `open_session` 传入副本的绝对路径和 `desktop: true`，或用 `list_sessions` 查找已有会话。管理器会分配端口。在**设置 → 会话**中核对外层工程包路径，选择**复制会话 ID**。

```json
{"name":"open_session","arguments":{"project":"C:\\Music\\Drafts\\Duo.veltopack","desktop":true}}
```

## 2. 绑定两个客户端并打开桌面端

在两个客户端中分别用 `{}` 调用 `list_sessions`。在 `result.sessions` 中核对完整路径，将 `SESSION` 替换成对应行的 `session_id`。保持各自的桥接进程运行。每个进程为绑定的每个会话保留一个套接字。即使只打开了一个工程，通过桥接进程调用工程操作也要带上 `session_id`。

1. 在 A 中调用 `bind_session`，传入 `session_id`、非空显示名称 `actor`（如 `Producer`）、`"workspace":"independent"` 和新建时私下收到的 `credential`。确认返回 `role: "owner"`。打开会话后仍需绑定 A。对于已有工程，使用 A 保存的凭据，或省略凭据以新的查看者身份加入，再请具有全工程 `manage` 能力的参与者授权。
2. 在 B 中绑定时省略凭据，妥善保存新发的凭据。绑定或调整权限后刷新 `tools/list`。用 `show_session` 打开桌面窗口或将其切到前台。

```jsonl
{"name":"bind_session","arguments":{"session_id":"SESSION","actor":"Keys arranger","workspace":"independent"}}
{"name":"show_session","arguments":{"session_id":"SESSION"}}
{"name":"list_participants","arguments":{"session_id":"SESSION"}}
```

核对两次绑定回复中的 `session_id` 和规范化的 `project` 路径，确认这两个字段与 `list_participants` 结果顶层及 `participants` 各行中的值一致。请始终核对外层工程包路径。顶层 `client_id` 标识调用方。每行代表一条当前连接，已验证的桌面端连接后也会列在其中。

| 字段 | 用法 |
| --- | --- |
| `actor` | 显示名称。可以重名，重连时也可以换名。 |
| `actor_id` | 授权和署名时使用的稳定身份标识。申请权限时提供这个 ID。 |
| `client_id` | 跟随时用于指定某条连接。使用相同凭据的两条连接共享身份和授权，各自有不同的客户端 ID。 |
| `role`、`tracks`、`capabilities` | 当前生效的权限。编辑前请再次核对。 |
| `following`、`following_client_id` | 是否正在跟随其他连接，以及跟随的目标。 |

每次不带凭据绑定都会新建一个查看者身份，并返回由 64 个小写十六进制字符组成的随机凭据。带凭据绑定时，引擎会验证凭据，恢复该身份**当前的授权**，不会再次返回凭据。凭据无效或已被撤权时，绑定失败。仅凭显示名称或上述两个公开 ID 都无法证明身份。

每条连接在绑定时选择 `workspace`。可直接编辑的所有者和编辑者默认使用 `"shared"`。即使用同一凭据的另一条连接正在使用 `"shared"`，本次也可以指定 `"independent"`。贡献者、审核者和查看者各自隔离。贡献者通过提案发布修改。绑定或授权变更后，用 `draft_status` 核对实际的 `workspace`。跟随选区不会切换工作区。

## 3. 授权并跟随选择

**由 A 申领所有权的新工程。** 在 A 中刷新 `list_participants`，等到标有 `actor_id: "desktop"` 的查看者出现，核对 B 的 `actor_id` 并替换下方的 `B_ACTOR_ID`。第一条调用允许 B 在 `keys` 轨道上工作。第二条允许桌面端审核提案和保存工程包。授权仍由 A 独自管理。

```jsonl
{"name":"set_participant","arguments":{"session_id":"SESSION","actor_id":"B_ACTOR_ID","role":"contributor","tracks":["keys"]}}
{"name":"set_participant","arguments":{"session_id":"SESSION","actor_id":"desktop","role":"owner","tracks":[],"capabilities":["review","edit","save","files"]}}
```

**已有工程。** 更改权限前先核对已有授权。轨道 ID 以 `get` 的返回值为准。请有管理权限的参与者为各方授权，让 A 编辑并保存增益、B 在 `keys` 轨道上参与创作、桌面端审核并保存。若桌面端具有相应的管理权限，请在**设置**中打开**会话**，为 B 选择**编辑权限**，再依次选择**贡献者**和**指定轨道**。

| 角色 | 默认能力 |
| --- | --- |
| `owner` | `edit`、`save`、`structure`、`propose`、`review`、`manage`、`files`、`plugins`、`devices`、`transport`、`undo` |
| `editor` | `edit`、`structure`、`propose`、`review`、`undo` |
| `contributor` | `edit`、`propose`、`undo` |
| `reviewer` | `propose`、`review` |
| `viewer` | 可读取工程，没有表中列出的任何能力。 |
| `revoked` | 无权访问工程。已有连接失去访问权限，撤权期间无法用该凭据绑定。 |

每次授权都会替换该身份所有连接的原有授权。省略 `capabilities` 时使用角色默认能力。显式列表要列出所有想保留的能力，传入 `[]` 会移除全部能力。若只给 B 授予 `["propose"]`，B 将无法编辑和撤销。本例请保留 B 的默认能力。

**保存需要单独授权。** 所有者默认拥有 `save`。要给编辑者授权，请在**设置 → 会话 → 编辑权限**中勾选**保存工作区**，或显式添加 `save`。要同时保留编辑者的默认权限，请传入 `"capabilities":["edit","structure","propose","review","undo","save"]`。保存前先核对 `can_save`。保存会写入整个工作区，包括其他参与者尚未保存的修改。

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

## 4. 分别编辑两份独立草稿

两个客户端分别调用 `get`，核对工程包路径和文档错误。确认双方的 `draft_status` 都返回 `workspace: "independent"`。以下每个示例的修订号都要替换为调用者当前的 `result.revision`。用 `shared_snapshot` 可读取上次保存的版本，并保留草稿。使用已有工程时，请按所打开副本中的轨道和初始值调整示例。

在 A 中，为事务命名并将 `keys` 的增益从 −9 dB 调至 −8 dB。检查 `dirty` 是否为真，已保存版本中的增益应仍为 −9 dB。

```jsonl
{"name":"transaction","arguments":{"session_id":"SESSION","revision":7,"name":"Raise keys by 1 dB","edits":[{"op":"set_track","track":"keys","gain":-8}]}}
{"name":"draft_status","arguments":{"session_id":"SESSION"}}
{"name":"shared_snapshot","arguments":{"session_id":"SESSION"}}
```

在 B 中，把声像稍向右移。此时 B 看到的增益仍是原值。使用 B 的最新修订号将草稿送审。

```jsonl
{"name":"set_track","arguments":{"session_id":"SESSION","revision":7,"track":"keys","pan":0.2}}
{"name":"submit_draft","arguments":{"session_id":"SESSION","revision":8,"title":"Pan keys slightly right"}}
```

## 5. 审核修改

B 提交的是当时的文本差异，后续编辑留在 B 的草稿中。私有媒体和二进制改动不能以这种方式送审。要更新待审提案，B 可调用 `update_draft_proposal`，传入当前草稿的 `revision`、`proposal_id`、提案当前的 `version` 和 `title`。要撤回提案，请用相同的修订号、提案 ID 和版本号调用 `withdraw_draft_proposal`，省略 `title`。

在**提案**中核对作者、工程、提案版本和差异，确认只改了声像后再接受。使用 API 的审核者须具备相应权限，先调用 `list_proposals`，检查 `stale`、`can_accept` 和 `can_reject`。请将示例中的 ID 和版本号替换成审阅过的提案 ID 和版本号，修订号用审核者自己的工作区修订号。

```jsonl
{"name":"list_proposals","arguments":{"session_id":"SESSION"}}
{"name":"resolve_proposal","arguments":{"session_id":"SESSION","revision":7,"proposal_id":"PROPOSAL_ID","version":1,"accept":true}}
```

草稿提案的初始版本为 `version: 1`。只有审核初始版本时，`resolve_proposal` 才可省略 `version`。更新后请重新审阅差异，并显式传入新版本号。接受和拒绝都要核对版本。接受前，引擎会复核已保存版本和双方当前权限，通过后只发布审阅过的差异。拒绝不会更改工程包。

## 6. 同步已通过审核的声像并保存增益

在 A 中查看 `behind`，比较 `base_revision` 和最新保存版本号 `shared_revision`。若落后，先预演 `sync_workspace`，检查 `diff` 和 `changed`。要合入已保存的修改并保留 A 的编辑，请用相同的工作区 `revision` 再次调用，改传 `preview: false`。遇到冲突或差异不符合预期时请暂停。

```jsonl
{"name":"draft_status","arguments":{"session_id":"SESSION"}}
{"name":"sync_workspace","arguments":{"session_id":"SESSION","revision":8,"preview":true}}
{"name":"sync_workspace","arguments":{"session_id":"SESSION","revision":8,"preview":false}}
```

用 `get` 确认增益为 −8 dB、声像为 0.2。核对 `draft_status` 中的 `can_save`，用**更新后**的 `revision` 保存。有改动时保存会自动生成 Git 提交，可用 `message` 指定提交说明。保存会保留撤销和重做记录。请核对已保存的文档，并在 `commits` 中查找这条说明。

```jsonl
{"name":"save_package","arguments":{"session_id":"SESSION","revision":9,"message":"Raise keys after pan review"}}
{"name":"shared_snapshot","arguments":{"session_id":"SESSION"}}
{"name":"list_commits","arguments":{"session_id":"SESSION"}}
```

替换工程包前，引擎会核对受影响的对象、当前权限范围和原包。若两人改了同一个音符，或无法确认依赖关系，整次提交都会失败。失败时保留草稿，请对照两个版本再调整。

## 7. 在共享工作区撤销

两位有权编辑的参与者绑定到 `"shared"` 后，看到同一份草稿和事务历史。如果 A 先调增益，另一位编辑者随后调声像，两人下一步撤销工程编辑时，目标都是声像调整。每条连接仍有独立选区。用 `list_transactions` 核对名称、`actor_id` 和 `applied` 状态。

除经验证的桌面端外，受管连接必须传入当前 `revision`，并将 `status.undo_id` 的原值作为 `transaction_id`。重做前先读更新后的状态，使用其中的 `status.redo_id`。若 ID 为 `null` 或目标已变，请暂停。以下数字仅示意先撤销再重做一次。

```jsonl
{"name":"list_transactions","arguments":{"session_id":"SESSION"}}
{"name":"get","arguments":{"session_id":"SESSION"}}
{"name":"undo","arguments":{"session_id":"SESSION","revision":14,"transaction_id":12}}
{"name":"redo","arguments":{"session_id":"SESSION","revision":15,"transaction_id":12}}
```

若要撤回更早的修改并保留后续工作，请按[操作指南](guide.zh.md)预演 `revert_transaction` 或 `revert_commit`。应用撤回会在草稿中新增一笔事务，需要另行保存才会发布。

## 8. 保留、丢弃或重连

- **[关闭工程](project-packages.zh.md)。** 先应用本地源码修改。用 `keep_draft` 在本机保留草稿。工程包没有已保存的 ID 时，只能在未经改动的原文件上恢复共享工作区。调用 `discard_draft` 时请设置 `only_mine: true`，保护其他编辑者的修改。两项操作都使用工作区当前的 `revision`。
- **重连。** 调用 `unbind_session` 并传入 `session_id` 可释放桥接进程中的一条连接。其他工程仍保持绑定。断线后，用 `list_sessions` 找到当前会话并核对路径。用保存的凭据绑定，选择同一工作区，改用新的 `client_id`。授权保存在本机，与工程路径和身份关联。只有临时 ID 的工程在重启后无法继承授权。如果无法确定某次写入是否成功，重试前请先核对工程和历史。
- **为所有人关闭会话。** 正常关闭受管桌面窗口，再断开其余客户端。最后一位参与者离开后，引擎会检查未完成的工作、未保留的草稿和未保存的插件改动。确认安全后，引擎会关闭该工程的插件宿主并立即退出。仅连接中断不会触发立即退出。
- **管理无桌面会话。** 启动后未打开过桌面的会话仍保留空闲等待时间，方便连续执行多条短连接 CLI 命令。要主动关闭空闲会话，请调用 `close_session` 并传入 `session_id`。若返回 `busy`，请检查会话列表中的 `desktop`、`participants` 和 `active`。没有强制关闭选项。

## 其他连接方式

**CLI。** 用 `velto-cli manage list_sessions` 查看 `result.sessions`。每行都包含 `session_id`、`project`、`port`、`pid`、`build` 和 `desktop`。需要常驻客户端时，运行 `velto-cli session --manager`，每行发送一个 JSON 对象。将工具名称作为 `op` 的值，其他参数与它放在同一层。例如，绑定后发送 `{"op":"list_participants","session_id":"SESSION"}`。

**本机会话管理器。** 使用 `velto-cli manage open_session -`，或运行同目录下的 `velto-manager.exe --request`。CLI 从标准输入读取参数并补上 `op`。管理器从标准输入读取包含 `"op":"open_session"` 的一行 JSON 请求，将一行 JSON 响应写入标准输出，必要时在后台启动 `velto-manager.exe --serve`。请将 `project` 设为 `.veltopack` 绝对路径，并提供布尔值 `desktop`。默认 `create: false` 打开已有工程包，`create: true` 只新建工程包。在 `settings` 和 `media_dirs` 中使用本机设置文件和获准访问的媒体目录的绝对路径。媒体目录列表不同或明确指定不同的设置文件时，无法复用会话。用 `show_session` 返回正在运行的窗口。

**直连 WebSocket。** 使用已核对的会话行中的端口连接 `ws://127.0.0.1:PORT/v1`。发送凭据前，在同一个套接字上发送 `{"op":"describe"}`，核对 `result.session_id` 和 `result.project` 是否均与会话行一致。如有不符，请停止。发送 `bind_session` 时带上会话 ID，随后直发引擎的请求省略路由字段 `session_id`。受管 CLI 和 MCP 桥在带凭据绑定时会执行 `describe` 检查。在 Windows 上，它们还会在每次受管绑定前核对已建立的回环连接两端，并确认服务端进程 ID 与管理器所列的一致。
