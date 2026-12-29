# 在受管工程中协作

[English](collaboration.md) | 中文

在 Windows x64 上，你可以同时打开两个工程，邀请多个本地智能体共同编辑其中一个。会话管理器（Manager）负责查找当前 Windows 账户下的会话。每个工程都有独立的引擎、修订号和撤销历史。客户端直接向对应引擎发送编辑请求。同一工程的所有参与者都能看到已保存的修改。

本例中，一个智能体提议将键盘轨的增益下调 2 dB，另一个智能体可以在你检查混音时调整铺底轨。获准的修改会直接写入打开的文件，请用副本练习。

## 1. 以受管模式打开工程

在仓库根目录用 PowerShell 运行 [Windows 启动脚本](../tools/Start-Velto.ps1)，显式加上 `-Managed`。系统会分配端口，无需指定 `-Port` 或 `--port`。固定端口的启动方式见[用户指南](guide.zh.md)。

```powershell
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $demo | Out-Null
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination $demo
.\tools\Start-Velto.ps1 -Managed -Project "$demo\Sketch.velto" -Settings "$demo\settings.json"
```

在**会话**中核对完整路径，选择**复制会话 ID**。也可以在仓库根目录另开一个终端列出会话。请使用同一目录中构建版本一致的可执行文件。

```powershell
.\target\use\velto.exe manage list_sessions
```

在 `result.sessions` 中找到你的副本。每行都包含 `session_id`、工程绝对路径 `project`、`port`、`pid`、`build` 和 `desktop`。将下文中的 `SESSION` 替换成完整的 `session_id`。务必核对路径，尤其是两个副本同名时。

## 2. 为每个智能体建立独立连接

每个智能体任选一种连接方式，保持连接直到审核结束。同一客户端可以绑定多个工程，每个工程各用一个套接字。要让第二个智能体加入同一工程，请另启一个客户端进程。

**CLI。** 使用启动脚本部署的可执行文件运行 `velto session --manager`。

```powershell
.\target\use\velto.exe session --manager
```

在该进程中逐行输入 JSON 对象，每次收到回复再继续。即使只打开一个工程，每条工程命令也要带上 `session_id`。

```jsonl
{"op":"bind_session","session_id":"SESSION","actor":"Keys reviewer"}
{"op":"get","session_id":"SESSION"}
{"op":"list_participants","session_id":"SESSION"}
```

**MCP。** 将宿主配置为通过标准输入输出运行 `velto mcp --manager`。使用 `target\use\velto.exe` 的绝对路径和参数 `["mcp","--manager"]`。多次调用之间保持同一个桥接进程运行。绑定前，`tools/list` 会列出四个管理工具和 `bind_session`。绑定后先刷新 `tools/list`，再调用 `get`。下面是完成相同步骤所用的 `tools/call` 参数。

```jsonl
{"name":"bind_session","arguments":{"session_id":"SESSION","actor":"Keys reviewer"}}
{"name":"get","arguments":{"session_id":"SESSION"}}
{"name":"list_participants","arguments":{"session_id":"SESSION"}}
```

将后续 CLI 示例改为 MCP 调用时，把 `op` 的值放入 `name`，把包括 `session_id` 在内的其余字段放入 `arguments`。工具出现在列表中并不代表已获授权。

**直连 WebSocket。** 用已核对的会话行中的端口连接 `ws://127.0.0.1:PORT/v1`。每个套接字都先发送上面的 `bind_session` 请求。引擎允许在绑定前用 `describe` 和 `status` 探测。绑定后，该套接字只能用于这个工程。随后直接发给引擎的请求省略路由字段 `session_id`，例如 `{"op":"list_participants"}`。

## 3. 核对参与者并授权

核对绑定结果中的 `session_id` 和 `project`。引擎会分配唯一的 `actor_id`。`actor` 是非空的显示名称，可以重名。每条新连接的初始状态都是 `role: "read"`、`tracks: []` 和 `following: false`。请将返回的 `actor_id` 告知桌面端用户。

在**会话**中选择**刷新参与者**，核对 ID。点击**编辑权限**，为第一个智能体选择**提交修改提案**，再点击**应用权限**。核对第二个智能体的 ID，选择**写入指定轨道**，只勾选 `pad` 后应用。

| 角色 | 参与者可以做什么 |
| --- | --- |
| `read` | 查看工程、提案和近期修改。将参与者改回此角色即可撤销编辑权限。 |
| `propose` | 预览支持的修改并提交给桌面端审核。轨道列表为空时，可对各轨道提出修改。提交提案不会改变工程。 |
| `write` | 在明确列出的轨道 ID 范围内直接提交支持的修改。至少要指定一个现有轨道 ID。修改共享音型时，授权范围必须覆盖使用它的所有轨道。 |

只有通过引擎私有管道验证的桌面端才能发出 `{"op":"set_participant","actor_id":"ACTOR_ID","role":"write","tracks":["pad"]}` 这样的授权命令。智能体可以查看 `list_participants` 返回的 `result.participants`。即使获得写入权限，智能体也不能自行授权、切换引擎中的工程、运行脚本或插件、打开设备或任意读写文件。 删除轨道会立即撤回对应权限。最后一条限定轨道消失或工程 ID 改变时降为 `read`。重建同名 ID 不会恢复授权。

各参与者默认独立选择。要查看桌面端用户的选择，发送 `{"op":"follow_selection","session_id":"SESSION","follow":true}`。将 `follow` 改为 `false` 再次发送，即可恢复独立选择。跟随选择不会改变修订号或轨道授权范围。

## 4. 提交并审核提案

在第一个智能体收到的 `get` 回复中，检查 `result.document.file` 和 `result.document.error`。如有错误，等工程修复后重新读取。用 `result.revision` 替换示例中的 `7`。[示例工程](../examples/Sketch.velto)中 `keys` 的初始增益为 −6 dB，下面填写的是调整后的绝对值。

```jsonl
{"op":"propose_transaction","session_id":"SESSION","revision":7,"title":"Lower keys to -8 dB","edits":[{"op":"set_track","track":"keys","gain":-8}]}
{"op":"list_proposals","session_id":"SESSION"}
```

请让作者保持在线。在经过验证的桌面端打开**提案**，刷新列表并选择**审阅提案**。检查差异，确认只改动了 `keys` 的增益，再选择**接受提案**或**拒绝提案**。

客户端可以在 `result.proposals` 中核对作者、`proposal_id`、差异 `diff` 和过期标记 `stale`。只有经过验证的桌面端才能处理提案。接受提案的命令为 `{"op":"resolve_proposal","revision":7,"proposal_id":"PROPOSAL_ID","accept":true}`，请使用当前修订号。用 `accept: false` 拒绝会移除提案，工程不会增加撤销步骤。 另请查看 `can_accept`。作者断线或被撤权后，可能同时出现 `stale: false` 和 `can_accept: false`。同名新连接不能继承旧身份。

接受时，引擎会重新检查作者当前的权限、工程、修订号、源文本和预览结果，再以一笔事务应用修改。如果其他修改已使提案过期，请丢弃旧提案，读取最新工程后重新提交。重启后仍可查看已保存的提案，但只能接受本次会话中提交的提案。

## 5. 提交独立修改

第二个智能体可以用当前修订号调用 `transaction`，严格按版本写入。如果其他人抢先修改了工程，请重新读取并核对这批修改。若希望预览和提交之间允许存在无关修改，可改用 `merge_transaction`。先用负责铺底轨的智能体读到的当前修订号替换 `8`。

```jsonl
{"op":"merge_transaction","session_id":"SESSION","revision":8,"preview":true,"edits":[{"op":"set_track","track":"pad","pan":0.2}]}
{"op":"merge_transaction","session_id":"SESSION","revision":8,"base":"BASE","edits":[{"op":"set_track","track":"pad","pan":0.2}]}
```

先检查第一条命令的回复，再发送第二条。用 `result.base` 替换 `BASE`，保留**预览时的原修订号和完全相同的编辑内容及顺序**。别人修改 `keys` 的增益，可能不影响这次对 `pad` 声像的调整。如果依赖项发生变化，或引擎无法确认修改彼此独立，就会返回 `conflict`，整批修改都不会应用。此时请重新读取并预览。提交成功后，这个 `base` 即失效。

## 6. 撤销前先查看历史

运行 `{"op":"list_changes","session_id":"SESSION"}`。在 `result.changes` 中找到 `transaction_id`、`actor` 和 `revision`，检查 `parameters`、`dependencies`、`blocked_by` 和 `can_undo`。例如，后来对键盘轨增益的修改可能不影响撤销先前对铺底轨声像的调整。若后来又修改了同一声像参数，就不能单独撤销先前的调整。

在桌面端打开**选择性撤销**，找到可以单独撤销的增益或声像修改，选择**撤销这次修改**。桌面端会发送 `{"op":"undo_change","revision":10,"transaction_id":"TRANSACTION_ID","actor":"ACTOR_ID"}`，使用**当前**修订号和选中记录里的两个标识符。省略 `actor` 时默认为调用者。选择性撤销会记为一次新编辑，保留其他独立修改。若无法单独撤销，请先检查当前混音再做修正。全局撤销可能会撤销别人的最新修改。 `can_undo` 随调用者而异。参与者只能撤销本人在当前写入范围内且满足条件的变更。

使用常驻 CLI 或 MCP 桥时，向 `unbind_session` 传入选定的 `session_id`，仅释放该连接。重新加入时需再次绑定并申请所需的轨道权限，其他工程仍保持连接。

## 7. 查找、重新显示或关闭会话

管理操作可以通过 `velto manage` 调用，也可以向同一构建版本的 `velto-engine.exe --manage` 的标准输入发送一行 JSON。标准输出返回一行回复，成功时包含 `ok` 和 `result`，失败时包含 `ok: false`、`code` 和 `error`。例如，在 PowerShell 中可以直接运行以下命令列出会话。

```powershell
'{"op":"list_sessions"}' | .\target\use\velto-engine.exe --manage
```

| 管理请求 | 使用场景 |
| --- | --- |
| `{"op":"list_sessions"}` | 查找当前会话 ID 和路径。请求超时后也可用它确认状态。 |
| `{"op":"open_session","project":"C:\\Music\\Mix.velto","desktop":false,"media_dirs":[]}` | 打开另一个工程。路径解析后若指向已打开的同一文件，则复用会话。返回一行会话信息。将 `desktop` 设为 `true` 可显示桌面窗口。 |
| `{"op":"show_session","session_id":"SESSION"}` | 打开已有会话的桌面窗口或将其切到前台，无需以参与者身份加入。 |
| `{"op":"close_session","session_id":"SESSION"}` | 请求为所有人关闭会话。先保存草稿、结束正在进行的工作、关闭桌面窗口，并让参与者断开连接。会话忙碌时会拒绝关闭。 |

`open_session` 必须提供工程绝对路径和布尔值 `desktop`。可选参数 `create` 默认为 `false`，设为 `true` 可在已有目录中新建尚不存在的 `.velto` 文件。可选参数 `settings` 接受 `.json` 文件的绝对路径。`media_dirs` 默认为 `[]`，只填写用户已批准的目录绝对路径。媒体目录列表不一致，或明确指定了不同的设置文件，都会导致复用失败。要沿用原设置返回已有会话，请使用 `show_session`。

连接中断后，请用 `list_sessions` 核对会话并重新绑定。即使显示名称相同，新的 `actor_id` 也从只读权限开始。若不确定上次写入是否成功，请先核对工程和历史，再决定是否重试。请桌面端用户确认新 ID，只恢复仍然需要的权限。

工作结束后，结束 CLI 输入或停止 MCP 桥接进程以释放连接。另开终端，替换下方的 `SESSION` 后请求关闭会话。若返回 `busy`，请检查会话列表中的 `desktop`、`participants` 和 `active`。没有强制关闭选项。

```powershell
'{"session_id":"SESSION"}' | .\target\use\velto.exe manage close_session -
```
