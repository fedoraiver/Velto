# 模块地图

[English](STRUCTURE.md) | 中文

[文档首页](../README.zh.md) · [运行架构](ARCHITECTURE.zh.md) · [界面导览](../studio.zh.md)

先找到关心的功能。下表每一行都链接到实现文件，并列出可以搜索的代码符号。[工作区清单](../../Cargo.toml)按程序和共享库划分代码，各包的 Rust 模块都位于自己的 `src/` 目录下。

## 程序入口与共享数据

| 从哪里读起 | 关键符号 | 职责 |
| --- | --- | --- |
| [engine/src/main.rs](../../engine/src/main.rs) | `run`、`client`、`decode` | 打开一份工程，接受本机 WebSocket 连接，解析请求并排队交给会话处理。 |
| [ui/src/main.rs](../../ui/src/main.rs) | `main`、`render`、`Studio::receive` | 启动 Bevy，根据快照和命令响应更新界面，组织面板，在线时转发控件操作。 |
| [cli/src/main.rs](../../cli/src/main.rs) | `run`、`forward` | 读取命令行参数或 UTF-8 标准输入。普通调用发送一次请求，`mcp` 子命令启动桥接服务。 |
| [cli/src/mcp.rs](../../cli/src/mcp.rs) | `serve`、`reply` | 通过标准输入输出处理 JSON-RPC，把工具发现与调用转成引擎请求，再封装返回结果。 |
| [protocol/src/lib.rs](../../protocol/src/lib.rs) | `command`、`Client`、`Document`、`Status` | 定义传输数据类型、拍位换算、轨道可听性规则和同步 WebSocket 客户端。这个库没有独立进程。 |

## 引擎内部

| 功能 | 文件与符号 | 输入和结果 |
| --- | --- | --- |
| 操作清单 | [api.rs](../../engine/src/api.rs) · `Command`、`describe` | 带标签的枚举定义操作名、参数类型和双语说明。根据这些定义生成 GUI 和 MCP 共用的工具清单。 |
| 会话与历史 | [session.rs](../../engine/src/session.rs) · `Session::execute`、`save`、`poll`、`external`、`install` | 执行命令，核对版本，保存修改，管理撤销与重做。复查监听结果，确认外部变化后清空历史。载入有效编排，更新选区和播放数据。 |
| 工程语法 | [format.rs](../../engine/src/format.rs) · `Reader`、`parse`、`read` | 把 UTF-8 原文转成 `Project` 或带行号的诊断。解析音型引用，展开重复并应用移调。 |
| 局部编辑 | [edit.rs](../../engine/src/edit.rs) · `property` | 在原文中改一个速度或混音参数值。轨道缺少该属性时，在轨道声明下方插入。结果交由会话校验并保存。 |
| 文件监听 | [reload.rs](../../engine/src/reload.rs) · `Watcher`、`read_text` | 在大小限制内读取 UTF-8 文件，过滤短暂变化。两个监听器分别将最近稳定的文本或读取错误交给 `Session` 和 `SettingsStore`。 |
| 播放 | [audio.rs](../../engine/src/audio.rs) · `Audio`、`Playback`、`Shared` | 把带时间信息的发声事件分配到预先准备的声部。设备回调混合采样，并回报位置和播放状态。 |
| 本机偏好 | [settings.rs](../../engine/src/settings.rs) · `SettingsStore` | 独立于工程加载、监听和保存语言偏好，提供当前配置路径和错误信息。 |
| 请求语言 | [i18n.rs](../../engine/src/i18n.rs) · `Lang`、`with_lang`、`tr` | 在本次请求内选用英文或中文，结束后恢复之前的语言。 |

## 工作站窗口内部

| 板块 | 文件与符号 | 窗口本地负责的工作 |
| --- | --- | --- |
| 工具栏、状态栏、设置 | [main.rs](../../ui/src/main.rs) · `Studio::draw`、`toolbar`、`Preferences::draw` | 布局、当前标签、界面文案和提示。播放控制、历史操作与语言修改都交给引擎。 |
| 编排区与钢琴卷帘 | [arrangement.rs](../../ui/src/arrangement.rs) · `Timeline`、`arrangement`、`piano` | 把拍位和音高映射到屏幕，绘制片段和音符，将点击转为 `select`、`seek` 或 `set_track`。 |
| 工程源码与操作面板 | [editor.rs](../../ui/src/editor.rs) · `Draft`、`Palette`、`template` | 保存未提交的草稿和起始版本。根据操作清单生成可编辑的 JSON 参数，显示执行结果。 |
| 网络线程 | [remote.rs](../../ui/src/remote.rs) · `Remote`、`connected`、`Event` | 在渲染线程之外执行阻塞式网络调用。发送命令、轮询快照、更新操作清单并处理重连。 |
| 界面联动测试 | [live_tests.rs](../../ui/src/live_tests.rs) · `live_gui_parity` | 仅在测试中编译。在内存中点击实际的 egui 控件，并与独立引擎的结果核对。 |

## 配套目录与脚本入口

- [Start-Velto.ps1](../../tools/Start-Velto.ps1) 在 Windows 上启动会话。[Sketch.velto](../../examples/Sketch.velto) 是可编辑的示例工程。[assets](../../assets/) 保存设计图片，工具栏图标由 `logo` 函数绘制。
- [e2e.py](../../tools/e2e.py) 启动隔离的程序来运行[跨客户端测试](TESTING.zh.md)。它与启动脚本都从 `target/debug` 查找程序。
- [doc_sync.py](../../tools/doc_sync.py) 检查 Markdown 文档对，[test_doc_sync.py](../../tools/test_doc_sync.py) 测试检查器，[GitHub 工作流](../../.github/workflows/docs.yml)运行这两项检查。文档命名和位置见[开发约定](../../AGENTS.zh.md)。
- [review-docs](../../.agents/skills/review-docs/SKILL.zh.md) 负责组织事实核查、翻译和独立复审。它的 [PowerShell 入口](../../.agents/skills/review-docs/scripts/check-docs.ps1)运行本地链接检查并记录审查依据。
