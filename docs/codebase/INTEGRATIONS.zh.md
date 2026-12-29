# 客户端连接与存储

[English](INTEGRATIONS.md) | 中文

[文档首页](../README.zh.md) · [操作手册](../guide.zh.md) · [运行架构](ARCHITECTURE.zh.md)

## 连接共享会话

本机客户端默认把 JSON 发往 `ws://127.0.0.1:47351/v1`。每个引擎只服务一份工程。如果同时运行多个引擎，先选择目标工程的端口，再用 `get` 核对 `result.document.file`，确认后再编辑。

| 客户端 | 连接生命周期 | 结果去向 |
| --- | --- | --- |
| [图形界面](../../ui/src/remote.rs) | 后台线程保持一条 WebSocket 连接。先通过 `describe` 获取英文操作清单，再调用 `sync`，之后才发布首个快照。 | `Event::Snapshot` 更新显示，`Event::Response` 提供命令结果，`Event::Preferences` 更新语言和清单。 |
| [命令行](../../cli/src/main.rs) | `velto <op>` 每次调用建立新连接。`velto session` 保持同一条连接，逐行读取包含 `op` 的完整 JSON 命令，直到输入结束。 | 两种模式都为每条请求打印一条响应。单次调用失败时退出码非零。会话模式下请逐条检查响应的 `ok`。 |
| [MCP](../../cli/src/mcp.rs) | `velto mcp` 通过标准输入输出逐行交换 JSON-RPC 消息。起初每次转发单独建立连接。首次收到实时 MIDI、准备输入或录制请求后，后续调用复用该连接。 | `tools/list` 合并引擎的 `describe` 清单和已公开的扩展。`tools/call` 把序列化后的响应放入 `result.content[0].text`，用 `isError` 标记失败。 |
| [Node.js SDK](../javascript.zh.md) | 独立的 Node.js 进程通过 WebSocket 直连引擎。 | 读取快照，预览并提交事务，或轮询[订阅的事件](../events.zh.md)。 |

图形界面的操作面板、单次命令行调用和 MCP 桥接共用 [command](../../protocol/src/lib.rs)，将操作名写入 `op`。参数对象里再传一次 `op` 会被拒绝。直接使用 WebSocket 时由调用方自行填写 `op`。手册对照了[三个客户端如何执行同一次定位](../guide.zh.md)。

每条 WebSocket 文本消息发送一个 JSON 对象。[连接处理函数](../../engine/src/main.rs)解析命令，拿到响应后才处理下一条消息。操作清单和诊断始终使用英文。

## 选择合适的读取操作

| 需求 | 请求 | 怎样理解结果 |
| --- | --- | --- |
| 整体情况 | `get` | 一次读到解析后的工程、原文、诊断、运行状态和设置。 |
| 准备编辑 | `source` | 将返回的 `source` 和 `revision` 配对使用。编辑前检查 `error`。 |
| 播放或选区 | `status` | 查看播放、选区、撤销可用性和音频错误，省去整份编排。 |
| 持续刷新 | 带 `since` 的 `sync` | 版本相同时返回 `document: null`。保留已有文档，仍要更新 `status`、`settings`、`settings_file`、`settings_error`、`backup_error` 和 `midi_ports`。省略 `since` 就会取得完整快照。 |

没有待执行命令时，界面网络线程在播放期间最多等 33 毫秒，空闲时最多等 100 毫秒，然后再次轮询。偏好变化时同步更新界面语言、桌面设置和最近工程列表。

## 工程存储与恢复

| 需要保留什么 | 引擎保存哪些内容 |
| --- | --- |
| `.velto` 和同目录下的 `.velto-resources` | 原文指定当前定义和各个放置实例。[资源池](../../engine/src/resource_pool.rs)保留音型和曲线的版本、媒体引用、插件的不透明状态和保护标记。在同一目录中，资源清单按已保存的工程 ID 区分。尚未保存 ID 时按文件名区分。 |
| 媒体原件，包括录制的 WAV | 工程保存路径和源文件的范围信息。工程副本、模板和备份保留这些引用。迁移后用 `check_media` 检查相对路径，再用 `edit_media` 重新链接缺失的原件。 |
| [模板](../../engine/src/templates.rs) | `save_template` 在设置文件旁写入 `templates/project-<id>.velto-template` 并复制资源。`new_from_template` 生成新的工程 ID，将所有客户端切换到新文件。 |
| [自动备份](../../engine/src/session/backups.rs) | 若设置文件为 `settings.json`，请保留同目录下完整的 `settings.backups` 目录。后台线程保存有效原文和资源，包括未使用的版本，最后写入元数据。备份不含草稿、会话历史和信任决定。 |

用 `save_copy` 创建独立副本，或用 `recover_backup` 从校验过的快照恢复。两者都保留对外部原件的引用。用 `collect_project` 将已授权的原件和素材保留版本收集到可移动的文件夹中。[便携索引](../../engine/src/resource_pool/collect.rs)保留相对路径供复用，在创建普通副本和备份时将其转换为绝对路径。这三项操作都会分配新的工程 ID，当前会话仍打开原工程。保留策略、冲突和恢复方法见[用户手册](../guide.zh.md)。

## 权限与进程边界

- [引擎](../../engine/src/main.rs)绑定到 IPv4 本机回环地址，检查 `/v1` 路径并拒绝携带 `Origin` 请求头的连接。客户端标签用于标记事件来源。引擎没有逐客户端登录或只读角色，请只连接可信的本机客户端。Velto 自身不需要模型 API 密钥或数据库。
- [设置模块](../../engine/src/settings.rs)在 Windows 上使用 `%APPDATA%\Velto\settings.json`，缺少该环境变量时从用户目录推导。其他平台使用绝对路径 `XDG_CONFIG_HOME` 或 `$HOME/.config`，再拼接 `velto/settings.json`。可用 `--settings` 指定路径。`get_settings` 返回实际的 `settings_file`。文件无效时沿用上次有效语言，并在 `settings_error` 中报告问题。
- [用户动作](../automation.zh.md)来自本机通过 `--actions` 指定的清单。引擎核对脚本摘要、授权和执行条件。[Python 工作进程](../../engine/src/scripts.rs)接收按权限筛选的快照，返回编辑提案或待执行请求。这些检查约束 SDK 的使用。Python 仍以当前用户的操作系统权限运行。用户动作必须启用 `expose_to_mcp` 才能通过 MCP 调用。
- 通过身份校验的桌面可按用户操作连接 [MIDI 端口](../midi-ports.zh.md)、准备[音频输入](../devices.zh.md)及开始录音。其他客户端仍需启动时显式授权。`--allow-midi` 共享指定端口，`--allow-audio-input` 共享输入监听，`--allow-audio-recording` 共享输入和录音。工程、模板、布局和保存的偏好都不能授权。 这些共享参数仅限普通会话。有轨道写权限的受管参与者也不能操作设备。 要从工程包开始音频录制，请先收集成直接复制的文件夹并打开副本。
- [录制 MIDI](../midi-recording.zh.md)时，同一次录制要使用同一条连接。录音时请使用直接准备该输入的连接。保存录音会生成独立的 WAV，并在一个撤销步骤中加入媒体引用和片段。撤销后 WAV 文件仍在。
- Windows x64 支持[查找 VST2、VST3 和 CLAP 插件](../plugin-discovery.zh.md)。原生扫描在子进程中以用户权限运行原生代码。在通过身份校验的桌面直接扫描、启动[宿主](../plugin-host.zh.md)或打开受支持的编辑器时，Velto 不会另行弹窗确认。其他客户端沿用原有权限限制。工作进程核对模块身份。[离线适配器](../adapters.zh.md)模拟状态和参数变化。实例报告 `can_save_state: true` 时，点击**保存插件状态**可将状态提交到共享历史。 独立启动的 GUI 或 CLI 仍需本机确认。MCP 和脚本不能启动宿主或操作编辑器。

## 失败与恢复

共用的 WebSocket 客户端设置了 1 秒的 TCP 连接超时和 8 秒的读写超时。引擎同时最多接受 32 个连接，套接字读写超时设为 30 秒。实时输入和录制请求会关闭该连接的空闲读取超时。断开时引擎释放该连接按住的音符，丢弃尚未提交的录制内容。界面断开后会等 750 毫秒，丢弃排队中的请求，重连后用 `sync` 获取完整快照。响应丢失时无法确定写入是否已生效，请先读回当前状态，再决定是否重试。

- [引擎响应](../../engine/src/session.rs)包含 `ok`。失败时查看 `code` 和 `error`。会话层错误还会带上 `revision`。如果在更早的请求解析阶段失败，可能收到 `bad_request`。
- [命令行转发](../../cli/src/main.rs)区分本地参数错误（`cli`）与连接、发送请求或读取响应时的错误（`transport`）。[桥接服务](../../cli/src/mcp.rs)在本地处理初始化，需用 `tools/list` 确认引擎可达。获取操作清单失败时返回 JSON-RPC 错误 `-32603`。
- 调用 `tools/call` 时提供字符串或整数类型的 `id`。桥接服务会忽略没有 `id` 的通知。缺少工具名或在 `arguments` 中传入 `op` 时，返回 JSON-RPC 错误 `-32602`。请求一经转发，传输错误和引擎错误都会写入 `result.content[0].text`，并将 `result.isError` 设为 `true`。
