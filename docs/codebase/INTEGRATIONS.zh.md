# 客户端连接与存储

[English](INTEGRATIONS.md) | 中文

[文档首页](../README.zh.md) · [操作手册](../guide.zh.md) · [运行架构](ARCHITECTURE.zh.md)

## 同一个会话的三种入口

三个客户端默认都把 JSON 发往 `ws://127.0.0.1:47351/v1`。每个引擎只服务一份工程。如果同时运行多个引擎，先选择目标工程的端口，再用 `get` 核对 `result.document.file`，确认后再编辑。

| 客户端 | 连接生命周期 | 结果去向 |
| --- | --- | --- |
| [图形界面](../../ui/src/remote.rs) | 后台线程保持一条 WebSocket 连接。先调用 `sync`，再通过 `describe` 获取对应语言的操作清单，之后才发布首个快照。 | `Event::Snapshot` 更新显示，`Event::Response` 提供命令结果，`Event::Preferences` 更新语言和清单。 |
| [命令行](../../cli/src/main.rs) | 每次转发命令都建立新连接。可直接传 JSON 对象，也可以传 `-` 从标准输入读取。 | 标准输出打印一条 JSON 响应。失败时退出码非零。 |
| [MCP](../../cli/src/mcp.rs) | 客户端启动 `velto mcp`，通过标准输入输出逐行交换 JSON-RPC 消息。每次转发工具请求都单独建立 WebSocket 连接。 | `tools/list` 获取引擎操作清单。`tools/call` 将序列化后的响应放入 `result.content[0].text`，用 `isError` 标记失败。 |

图形界面的操作面板、命令行和 MCP 桥接共用 [command](../../protocol/src/lib.rs)，将操作名写入 `op`。参数对象里再传一次 `op` 会被拒绝。直接使用 WebSocket 时由调用方自行填写 `op`。手册对照了[三个客户端如何执行同一次定位](../guide.zh.md)。

每条 WebSocket 文本消息发送一个 JSON 对象。[连接处理函数](../../engine/src/main.rs)在解析命令前取出可选的顶层字段 `lang`（`"en"` 或 `"zh"`），仅为本次请求指定语言。同一连接上，处理函数拿到响应后才处理下一条请求。

## 选择合适的读取操作

| 需求 | 请求 | 怎样理解结果 |
| --- | --- | --- |
| 整体情况 | `get` | 一次读到解析后的工程、原文、诊断、运行状态和设置。 |
| 准备编辑 | `source` | 将返回的 `source` 和 `revision` 配对使用。编辑前检查 `error`。 |
| 播放或选区 | `status` | 查看播放、选区、撤销可用性和音频错误，省去整份编排。 |
| 持续刷新 | 带 `since` 的 `sync` | 版本相同时返回 `document: null`。保留已有文档，仍要更新 `status`、`settings`、`settings_file` 和 `settings_error`。省略 `since` 就会取得完整快照。 |

没有待执行命令时，界面网络线程在播放期间最多等 33 毫秒，空闲时最多等 100 毫秒，然后再次轮询。语言或设置错误变化会触发操作清单刷新，必要时重新请求完整文档，以便在同一版本下更新诊断语言。

## 文件、设备与信任范围

- [引擎](../../engine/src/main.rs)绑定到 IPv4 本机回环地址，检查 `/v1` 路径并拒绝携带 `Origin` 请求头的连接。没有逐客户端登录或只读角色，请只连接可信的本机客户端。Velto 自身不需要模型 API 密钥或数据库。
- [设置模块](../../engine/src/settings.rs)在 Windows 上使用 `%APPDATA%\Velto\settings.json`，缺少该环境变量时从用户目录推导。其他平台使用绝对路径 `XDG_CONFIG_HOME` 或 `$HOME/.config`，再拼接 `velto/settings.json`。可用 `--settings` 指定路径。`get_settings` 返回实际的 `settings_file`。文件无效时沿用上次有效语言，并在 `settings_error` 中报告问题。
- [音频后端](../../engine/src/audio.rs)使用系统默认输出设备及其默认采样格式。打开失败时仍然可以编辑。恢复设备后重新调用 `play` 即可重试。

## 失败与恢复

共用的 WebSocket 客户端设置了 1 秒的 TCP 连接超时和 8 秒的读写超时。引擎将套接字读写超时设为 30 秒，同时最多接受 32 个客户端连接。界面断开后会等 750 毫秒，丢弃排队中的请求，重连后用 `sync` 获取完整快照。响应丢失时无法确定写入是否已生效，请先读回当前状态，再决定是否重试。

- [引擎响应](../../engine/src/session.rs)包含 `ok`。失败时查看 `code` 和 `error`。会话层错误还会带上 `revision`。如果在更早的请求解析阶段失败，可能收到 `bad_request`。
- [命令行转发](../../cli/src/main.rs)区分本地参数错误（`cli`）与连接、发送请求或读取响应时的错误（`transport`）。[桥接服务](../../cli/src/mcp.rs)在本地处理初始化，需用 `tools/list` 确认引擎可达。获取操作清单失败时返回 JSON-RPC 错误 `-32603`。
- 调用 `tools/call` 时提供字符串或整数类型的 `id`。桥接服务会忽略没有 `id` 的通知。缺少工具名或在 `arguments` 中传入 `op` 时，返回 JSON-RPC 错误 `-32602`。请求一经转发，传输错误和引擎错误都会写入 `result.content[0].text`，并将 `result.isError` 设为 `true`。
