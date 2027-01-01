# 模块地图

[English](STRUCTURE.md) | 中文

[文档首页](../README.zh.md) · [运行架构](ARCHITECTURE.zh.md) · [界面导览](../studio.zh.md)

按功能查找下表，从公开请求追踪到具体实现。[工作区清单](../../Cargo.toml)列出四个程序和两个共享 Rust 库。

## 程序入口与共享数据

| 从哪里读起 | 关键符号 | 职责 |
| --- | --- | --- |
| [engine/src/main.rs](../../engine/src/main.rs) | `run`、`client` | 打开一个 `.veltopack`，接受本机 WebSocket 连接，解析请求并排队交给会话处理。 |
| [manager/src/main.rs](../../manager/src/main.rs) · [请求客户端](../../protocol/src/manager.rs) | `--build-info`、`--request`、`--serve` | 报告构建信息、转发单条请求或运行本机会话管理器。 |
| [local/src/lib.rs](../../local/src/lib.rs) | [工程锁](../../local/src/project_lock.rs)、[用户数据](../../local/src/user_data.rs) | 管理器和引擎共用这套本机工具。 |
| [Manager](../../manager/src/manager.rs) · [启动引擎](../../manager/src/manager/engine.rs) | `open_session`、`list_sessions`、`show_session`、`close_session` | 按工程包和会话分发请求，检查能否复用，并为独占新建启动引擎。 |
| [ui/src/main.rs](../../ui/src/main.rs) | `main`、`Application::ui`、`Studio::receive` | 启动 eframe，根据快照和命令响应更新界面，组织面板，在线时转发控件操作。 |
| [cli/src/main.rs](../../cli/src/main.rs) | `run`、`forward` | 读取命令行参数或 UTF-8 标准输入。`session` 保持连接，`mcp` 启动桥接服务。 |
| [cli/src/mcp.rs](../../cli/src/mcp.rs) | `serve`、`reply` | 通过标准输入输出处理 JSON-RPC，把工具发现与调用转成引擎请求，再封装返回结果。 |
| [protocol/src/lib.rs](../../protocol/src/lib.rs) | `command`、`Client`、`Document`、`Status` | 定义传输数据类型、拍位换算、轨道可听性规则和同步 WebSocket 客户端。这个库没有独立进程。 |
| [parameters.rs](../../protocol/src/parameters.rs)、[curves.rs](../../protocol/src/curves.rs)、[links.rs](../../protocol/src/curves/links.rs) | `Parameter`、`CurveInstance`、`prepare_lanes` | 定义地址和范围，跟随音符 ID，为各个目标解析轴链接和变换。 |
| [time_map.rs](../../protocol/src/time_map.rs)、[routing.rs](../../protocol/src/routing.rs) | `Project::seconds_at`、`Project::routing` | 将工程拍位换算成时间，按信号依赖关系排列通道。 |

## 引擎内部

| 功能 | 文件与符号 | 输入和结果 |
| --- | --- | --- |
| 操作清单 | [api.rs](../../engine/src/api.rs) · `Command`、`describe` | 带标签的枚举定义操作名、参数类型和英文说明。根据这些定义生成 GUI 和 MCP 共用的工具清单。 |
| 会话与历史 | [session.rs](../../engine/src/session.rs) · `dispatch_from`、`execute_from`、`save`、`poll`、`install` | 串行执行命令，核对版本和文件内容，管理撤销与重做，接收外部改动并更新播放数据。 |
| 自动化 | [动作与事件](../../engine/src/automation/mod.rs)、[事务](../../engine/src/transaction.rs)、[脚本](../../engine/src/scripts.rs) | 校验动作的权限与上下文，启动脚本进程，按版本提交整批编辑。 |
| 工程语法 | [format.rs](../../engine/src/format.rs) · `Reader`、`parse`、`read` | 把 UTF-8 原文转成 `Project` 或带行号的诊断。解析音型引用，展开重复并应用移调。 |
| 工程编辑 | [edit.rs](../../engine/src/edit.rs)、[clips.rs](../../engine/src/edit/clips.rs)、[notes.rs](../../engine/src/edit/notes.rs) | 编辑轨道、片段实例或音符时构造候选文本和选区。 |
| 媒体 | [media.rs](../../engine/src/edit/media.rs)、[regions.rs](../../engine/src/edit/regions.rs)、[warp.rs](../../engine/src/edit/regions/warp.rs) | 调整源文件引用、片段边界、淡化和时间映射，保留原件。 |
| 曲线 | [curves.rs](../../engine/src/session/curves.rs)、[curve_io.rs](../../engine/src/session/curve_io.rs)、[quantize.rs](../../protocol/src/quantize.rs) | 编辑和采样曲线，预览导入和量化结果，导出曲线形状。 |
| 文件监听 | [reload.rs](../../engine/src/reload.rs) · `Watcher`、`read_text` | 在大小限制内读取 UTF-8 文件，过滤短暂变化。两个监听器分别将最近稳定的文本或读取错误交给 `Session` 和 `SettingsStore`。 |
| 音频图 | [audio.rs](../../engine/src/audio.rs)、[graph.rs](../../engine/src/audio/graph.rs)、[控制数据](../../engine/src/audio/controls/mod.rs) | 准备路由和控制数据，交换计划和报告，分块处理音频并限制每块的帧数。 |
| 设备与录音 | [devices.rs](../../engine/src/session/devices.rs)、[capture.rs](../../engine/src/audio/capture.rs)、[audio_recording.rs](../../engine/src/session/audio_recording.rs) | 检查输入权限和连接归属，将采集的帧送入队列，提交 WAV 引用和片段。 |
| MIDI | [端口](../../engine/src/session/midi_ports/mod.rs)、[实时输入](../../engine/src/session/midi_input.rs)、[录制](../../engine/src/session/recording.rs)、[文件](../../engine/src/midi.rs) | 为获准端口和实时触发事件设置路由，录制音符与控制消息，导入导出 MIDI 文件。 |
| 混音和分轨 | [exports.rs](../../engine/src/exports.rs)、[wav.rs](../../engine/src/audio/wav.rs)、[codecs.rs](../../engine/src/audio/codecs.rs)、[export_format.rs](../../engine/src/audio/export_format.rs) | 将工程快照加入导出队列，由后台线程编码立体声文件。 |
| 本机偏好 | [settings.rs](../../engine/src/settings.rs) · `SettingsStore` | 独立于工程加载、监听和保存语言、桌面、设备和备份偏好，提供当前配置路径和错误信息。 |
| 工程包 | [package_workspace.rs](../../engine/src/package_workspace.rs)、[managed.rs](../../engine/src/session/managed.rs)、[pack.rs](../../engine/src/session/pack.rs) | 校验工程包和私有工作副本，用 `save_package` 写回原包，或用 `pack_project` 另存为独立工程包。 |
| 归档与恢复 | [collect.rs](../../engine/src/session/collect.rs)、[templates.rs](../../engine/src/templates.rs)、[backups.rs](../../engine/src/session/backups.rs) | 导出归档目录，或从模板或经校验的备份创建新工程包。 |
| 资源管理器 | [resource_pool.rs](../../engine/src/resource_pool.rs)、[resources.rs](../../engine/src/session/resources.rs)、[purge.rs](../../engine/src/session/resources/purge.rs) | 保留版本，列出使用位置，复用或保护资源，校验清理预览。 |
| 插件 | [discovery.rs](../../engine/src/plugins/discovery.rs)、[windows.rs](../../engine/src/plugins/windows.rs)、[CLAP 宿主](../../engine/src/plugins/host/clap/mod.rs)、[plugin_history.rs](../../engine/src/session/plugin_history.rs) | 将发现和离线历史与[宿主工作进程](../../engine/src/plugins/host/mod.rs)及[编辑器授权](../../engine/src/session/plugin_editor.rs)分开处理。 |

## 工作站窗口内部

| 板块 | 文件与符号 | 窗口本地负责的工作 |
| --- | --- | --- |
| 工作区 | [main.rs](../../ui/src/main.rs)、[layout.rs](../../ui/src/layout.rs)、[workbench.rs](../../ui/src/workbench.rs) | 绘制停靠与分离面板，处理快捷键和菜单操作。 |
| 偏好设置 | [preferences.rs](../../ui/src/preferences.rs)、[theme.rs](../../ui/src/theme.rs)、[actions.rs](../../ui/src/actions.rs) | 配置颜色、尺寸、快捷键、工具栏与手势。 |
| 自定义面板 | [编辑器](../../ui/src/custom_panels/editor.rs)、[绘制](../../ui/src/custom_panels/render.rs)、[音乐控件](../../ui/src/music_controls/mod.rs) | 绑定动作、旋钮、推子和电平表，与混音台共用命令和快照。 |
| 输入 | [键盘](../../ui/src/keyboard/mod.rs)、[MIDI 学习](../../ui/src/midi_learn/mod.rs)、[设备](../../ui/src/devices.rs) | 编辑分层、映射和设备偏好。访问权限由引擎管理。 |
| 编排区与钢琴卷帘 | [arrangement.rs](../../ui/src/arrangement.rs)、[piano.rs](../../ui/src/arrangement/piano.rs) | 将拍位和音高映射到屏幕。拖动时预览，松开时提交修改。 |
| 曲线、媒体和资源 | [曲线](../../ui/src/curves/mod.rs)、[媒体](../../ui/src/media.rs)、[资源](../../ui/src/resources.rs) | 编辑曲线，预览片段改动，检查保留的版本。 |
| 检查器、混音和步进编辑 | [panels.rs](../../ui/src/panels.rs)、[widgets.rs](../../ui/src/widgets.rs)、[steps.rs](../../ui/src/steps.rs) | 显示工程属性、可编辑的混音通道和步进网格。 |
| 工程源码与操作面板 | [editor.rs](../../ui/src/editor.rs) · `Draft`、`Palette`、`template` | 保存未提交的草稿和起始版本。根据操作清单生成可编辑的 JSON 参数，显示执行结果。 |
| 网络线程 | [remote.rs](../../ui/src/remote.rs) · `Remote`、`connected`、`Event` | 在渲染线程之外执行阻塞式网络调用。发送命令、轮询快照、更新操作清单并处理重连。 |
| 界面联动测试 | [live_tests.rs](../../ui/src/live_tests.rs) · `live_gui_parity` | 仅在测试中编译。在内存中点击实际的 egui 控件，并与独立引擎的结果核对。 |

## 配套目录与脚本入口

- [Start-Velto.ps1](../../tools/Start-Velto.ps1) 在 Windows 上启动会话。仅当 `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack` 缺失时，脚本才从[出厂包](../../assets/templates/Sketch.veltopack)创建副本。[assets](../../assets/) 还保存出厂键位绑定、设计图片和翻译资源。
- [velto_sdk](../../tools/velto_sdk/__init__.py) 及其[工作进程](../../tools/velto_sdk/worker.py)支持受信的 Python 动作。[Node.js Manager 客户端](../../tools/velto-js/manager.mjs)负责打开和列出会话。[velto-js](../../tools/velto-js/index.mjs) 供 Node.js 客户端连接引擎。
- [e2e.py](../../tools/e2e.py) 使用 Cargo 调试输出目录中的程序启动隔离进程，运行[跨客户端测试](TESTING.zh.md)。调试输出目录通常是 `target/debug`。[启动脚本](STACK.zh.md)使用 `target/use` 中的部署。
- [doc_sync.py](../../tools/doc_sync.py) 检查 Markdown 文档对，[test_doc_sync.py](../../tools/test_doc_sync.py) 测试检查器，[GitHub 工作流](../../.github/workflows/docs.yml)运行这两项检查。文档命名和位置见[开发约定](../../AGENTS.zh.md)。
- [review-docs](../../.agents/skills/review-docs/SKILL.zh.md) 负责组织事实核查、翻译和独立复审。它的 [PowerShell 入口](../../.agents/skills/review-docs/scripts/check-docs.ps1)运行本地链接检查并记录审查依据。
