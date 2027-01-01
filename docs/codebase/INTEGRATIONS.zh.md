# 客户端连接与存储

[English](INTEGRATIONS.md) | 中文

[文档首页](../README.zh.md) · [操作手册](../guide.zh.md) · [运行架构](ARCHITECTURE.zh.md)

## 连接共享会话

默认由 [Manager](../../manager/src/manager.rs) 选择端口。用 `velto-cli manage list_sessions` 查找会话 ID、工程包绝对路径和端口。打开时调用 `open_session`，在 `project` 中传入 `.veltopack` 绝对路径，并传入布尔值 `desktop`。加上 `create: true` 可独占新建工程包。目标已存在时新建会失败，即使普通打开可以复用其会话。

只有无窗口新建（`create: true`、`desktop: false`）才能请求 `claim_owner: true`。请妥善保管返回的 `credential`，Manager 只返回一次。打开会话不会自动绑定参与者。角色、轨道权限和提案见[协作](../collaboration.zh.md)。

连接 `ws://127.0.0.1:PORT/v1`。连接受管会话时，先在同一条连接上调用 `describe`，确认 `result.session_id` 和 `result.project` 都与 Manager 的记录一致，再用 `bind_session` 发送凭据。省略凭据将以新查看者身份加入。每条连接分别选择 `workspace`。可直接编辑的所有者和编辑者默认使用 `"shared"`，可以请求 `"independent"`。贡献者、审核者和查看者各自隔离。

直连会话使用指定端口（默认 `47351`），无需通过 Manager 绑定。编辑前先核对 `get` 响应中的 `result.package.path`。

| 客户端 | 连接生命周期 | 结果去向 |
| --- | --- | --- |
| [图形界面](../../ui/src/remote.rs) | 后台线程保持一条 WebSocket 连接。先通过 `describe` 获取英文操作清单，再调用 `sync`，之后才发布首个快照。 | `Event::Snapshot` 更新显示，`Event::Response` 提供命令结果，`Event::Preferences` 更新语言和清单。 |
| [命令行](../../cli/src/main.rs) | `velto-cli session --manager` 保持参与者连接，按 `session_id` 分发命令。直连时，`velto-cli <op>` 每次调用新建连接，`velto-cli session` 保持同一条连接，逐行读取 JSON 命令。 | 逐条检查响应中的 `ok`。单次调用失败时退出码非零。 |
| [MCP](../../cli/src/mcp.rs) | `velto-cli mcp --manager` 通过标准输入输出将 JSON-RPC 请求转发到受管会话。新建需在本机用 `--allow-create-in` 授权。直连的 `velto-cli mcp` 在首次收到实时 MIDI、准备输入或录制请求后复用连接。 | `tools/list` 列出可用工具。`tools/call` 把序列化后的响应放入 `result.content[0].text`，用 `isError` 标记失败。 |
| [Node.js SDK](../javascript.zh.md) | 用 `createManager({ managerPath })` 和 `openSession` 获取会话记录。`connect({ ...row, actor })` 通过 WebSocket 以查看者身份加入。要用已有身份重新连接到独立工作区，请调用 `connect({ ...row, actor, credential, workspace: "independent" })`。 | 读取快照，预览并提交事务，或轮询[订阅的事件](../events.zh.md)。 |

图形界面的操作面板、单次命令行调用和 MCP 桥接共用 [command](../../protocol/src/lib.rs)，将操作名写入 `op`。参数对象里再传一次 `op` 会被拒绝。直接使用 WebSocket 时由调用方自行填写 `op`。手册对照了[三个客户端如何执行同一次定位](../guide.zh.md)。

每条 WebSocket 文本消息发送一个 JSON 对象。[连接处理函数](../../engine/src/main.rs)解析命令，拿到响应后才处理下一条消息。操作清单和诊断始终使用英文。

## 选择合适的读取操作

| 需求 | 请求 | 怎样理解结果 |
| --- | --- | --- |
| 工作区视图 | `get` | 读取工作文档、诊断和状态。直连会话还会返回本机设置。 |
| 受管草稿 | `draft_status` | 直接在 `result` 中核对 `workspace`、`can_save`、`revision`、`dirty`、`behind`、`base_revision` 和 `shared_revision`。 |
| 已保存的文档 | `shared_snapshot` | 在不改变工作区的情况下，将上次保存的版本与受管草稿对照。写入时使用工作区修订号。 |
| 准备编辑 | `source` | 将返回的 `source` 和 `revision` 配对使用。编辑前检查 `error`。 |
| 播放或选区 | `status` | 查看播放、选区、撤销可用性和音频错误，省去整份编排。 |
| 持续刷新 | 带 `since` 的 `sync` | 修订号相同时返回 `document: null`。保留已有文档，更新 `package` 和 `status`。受管参与者还要检查 `draft.shared_revision`。直连会话还会返回 `settings`、`settings_file`、`settings_error`、`backup_error` 和 `midi_ports`。省略 `since` 即可取得完整快照。 |

若要将较新保存的版本合入草稿，请先用工作区 `revision` 和 `preview: true` 预演 `sync_workspace`。核对 `diff` 和 `changed` 后，改传 `preview: false` 即可合并并保留草稿修改。后续请求请使用返回的 `revision`。

没有待执行命令时，界面网络线程在播放期间最多等 33 毫秒，空闲时最多等 100 毫秒，然后再次轮询。偏好变化时同步更新界面语言、桌面设置和最近工程列表。

## 工程存储与恢复

| 需要保留什么 | 引擎保存哪些内容 |
| --- | --- |
| `.veltopack` | 工程包的[工作目录](../../engine/src/package_workspace.rs)中有 `project.velto` 和位于 `.velto-resources` 的[资源池](../../engine/src/resource_pool.rs)。请随工程一同保存保留的音型和曲线版本、媒体引用、插件的不透明状态和保护标记。 |
| [工作区恢复](../../engine/src/session/draft_store/journal.rs) | 预写日志（WAL）和周期性快照保护未保存的修改，不依赖撤销历史。可用 `keep_draft` 在本机保留受管草稿。 |
| [本地 Git 历史](../../engine/src/session/version_git.rs) | 有修改时，保存会生成提交。`list_commits` 返回已保存的版本及其标签。`set_snapshot_tag` 按提交 ID 创建新标签，传入 `commit: null` 可删除标签。 |
| 素材 | 直接复制会把素材放入包内。通过链接引用的外部原件须在已授权的目录中保持可访问。引擎管理包内自有的生成素材无需通过命令行授权目录。原件移动后，用 `relink_media_link` 重新链接内容一致的原件。 |
| [模板](../../engine/src/templates.rs) | `save_template` 在设置文件旁保存模板和资源。`new_from_template` 写入新的 `.veltopack`，返回 `created: true`、`revision` 和新包绝对路径 `project`。 |
| [自动备份](../../engine/src/session/backups.rs) | 若设置文件为 `settings.json`，请保留同目录下完整的 `settings.backups` 目录。后台线程保存有效原文和资源，包括未使用的版本，最后写入元数据。备份不含草稿、会话历史和信任决定。 |

检查 `package.dirty`，用当前工作区的 `revision` 调用 `save_package`。受管会话中直接发布需要 `edit` 和 `save`。所有者默认拥有 `save`，编辑者需要单独获得这项权限。贡献者通过提案发布修改。保存前，请检查 `can_save` 并核对工作区中所有人待保存的修改。可用 `message` 填写 Git 提交说明。

要用已保存的版本替换工作区内容，请先保留待保存的修改，再用工作区 `revision`、字符串形式的提交 ID `commit` 和 `preview: true` 预演 `restore_snapshot`。核对差异后，改传 `preview: false` 再调用。若只需撤回一次提交，请预演 `revert_commit`。应用撤回产生实际修改时，草稿会新增一笔事务，Git 历史保持不变。

要生成独立的[工程包](../project-packages.zh.md)，先用 `pack_project` 预览，核对素材和目标路径，再带上返回的 `preview_id` 重发请求。用 `recover_backup` 从经校验的备份恢复时，目标为新的 `.veltopack`，返回 `revision` 和 `path`。这些操作和 `new_from_template` 都让当前会话留在原包。请选择未使用的目标路径，再用 `open_session` 单独打开新包。

`collect_project` 仅用于导出[归档目录](../../engine/src/session/collect.rs)。Velto 无法将该目录或其中的 `project.velto` 作为工程打开。请完整保留备份和模板材料，供各自的恢复操作使用。保留策略和冲突处理见[用户手册](../guide.zh.md)。

## 权限与进程边界

- [引擎](../../engine/src/main.rs)绑定到 IPv4 本机回环地址，检查 `/v1` 路径并拒绝携带 `Origin` 请求头的连接。直连会话信任本机客户端。客户端标签用于标记事件来源。受管会话另行检查参与者权限。Velto 自身不需要模型 API 密钥或数据库。
- [设置模块](../../engine/src/settings.rs)在 Windows 上使用 `%APPDATA%\Velto\settings.json`，缺少该环境变量时从用户目录推导。其他平台使用绝对路径 `XDG_CONFIG_HOME` 或 `$HOME/.config`，再拼接 `velto/settings.json`。可用 `--settings` 指定路径。`get_settings` 返回实际的 `settings_file`。文件无效时沿用上次有效语言，并在 `settings_error` 中报告问题。
- [用户动作](../automation.zh.md)来自本机通过 `--actions` 指定的清单。引擎核对脚本摘要、授权和执行条件。[Python 工作进程](../../engine/src/scripts.rs)接收按权限筛选的快照，返回编辑提案或待执行请求。这些检查约束 SDK 的使用。Python 仍以当前用户的操作系统权限运行。用户动作必须启用 `expose_to_mcp` 才能通过 MCP 调用。
- 通过身份校验的桌面可按用户操作连接 [MIDI 端口](../midi-ports.zh.md)、准备[音频输入](../devices.zh.md)及开始录音。其他客户端仍需启动时显式授权。`--allow-midi` 共享指定端口，`--allow-audio-input` 共享输入监听，`--allow-audio-recording` 共享输入和录音。工程、模板、布局和保存的偏好都不能授权。这些共享参数仅限直连会话。仅有轨道写权限不能操作设备。
- [录制 MIDI](../midi-recording.zh.md)时，同一次录制要使用同一条连接。录音时请使用直接准备该输入的连接。保存录音会生成独立的 WAV，并在一个撤销步骤中加入媒体引用和片段。撤销后 WAV 文件仍在。
- Velto 在 [Windows x64](../plugin-discovery.zh.md) 和 macOS arm64 上均可查找 VST2、VST3 和 CLAP 模块。原生扫描在子进程中以用户权限运行插件代码。在 Windows x64 上，通过身份校验的桌面端可直接扫描、启动[宿主](../plugin-host.zh.md)或打开受支持的编辑器，Velto 不会另行请求确认。在 macOS arm64 上，每次请求打开 CLAP 或 VST2 的 Cocoa 编辑器都要单独批准。工作进程核对模块身份。[离线适配器](../adapters.zh.md)模拟状态和参数变化。实例报告 `can_save_state: true` 时，点击**保存插件状态**可将状态记入当前工作区的历史。在 Windows 上，独立启动的 GUI 或 CLI 要启动宿主，需要本机批准或已有匹配的授权记录。MCP 和脚本不能启动宿主或操作编辑器。

## 失败与恢复

共用的 WebSocket 客户端设置了 1 秒的 TCP 连接超时和 8 秒的读写超时。引擎同时最多接受 32 个连接，套接字读写超时设为 30 秒。实时输入和录制请求会关闭该连接的空闲读取超时。断开时引擎释放该连接按住的音符，丢弃尚未提交的录制内容。界面断开后会等 750 毫秒，丢弃排队中的请求，重连后用 `sync` 获取完整快照。响应丢失时无法确定写入是否已生效，请先读回当前状态，再决定是否重试。

- [引擎响应](../../engine/src/session.rs)包含 `ok`。失败时查看 `code` 和 `error`。会话层错误还会带上 `revision`。如果在更早的请求解析阶段失败，可能收到 `bad_request`。
- [命令行转发](../../cli/src/main.rs)区分本地参数错误（`cli`）与连接、发送请求或读取响应时的错误（`transport`）。[桥接服务](../../cli/src/mcp.rs)在本地处理初始化，需用 `tools/list` 确认引擎可达。获取操作清单失败时返回 JSON-RPC 错误 `-32603`。
- 调用 `tools/call` 时提供字符串或整数类型的 `id`。桥接服务会忽略没有 `id` 的通知。缺少工具名或在 `arguments` 中传入 `op` 时，返回 JSON-RPC 错误 `-32602`。请求一经转发，传输错误和引擎错误都会写入 `result.content[0].text`，并将 `result.isError` 设为 `true`。
