# 技术栈与启动

[English](STACK.md) | 中文

[文档首页](../README.zh.md) · [模块地图](STRUCTURE.zh.md)

## Cargo 构建了什么

[工作区](../../Cargo.toml)采用 Rust 2024 和 Cargo 依赖解析器第 3 版。四个包继承版本号 `0.1.0`，都禁用了发布。Edition 指定语言规则，仓库没有固定编译器版本。使用近期稳定版工具链，并按 [Cargo.lock](../../Cargo.lock) 锁定的版本构建。

| 包 | 产物 | 直接依赖及用途 |
| --- | --- | --- |
| [velto-protocol](../../protocol/Cargo.toml) | 共享 Rust 库 | `serde` 和 `serde_json` 处理请求与快照的序列化，`schemars` 描述曲线、设备和 MIDI 等输入，`tungstenite` 提供同步 WebSocket 客户端。 |
| [velto-engine](../../engine/Cargo.toml) | 工程服务进程 | `tungstenite` 接受本机连接，Serde 解析 `Command`，`schemars` 生成操作清单。`tempfile` 暂存待写文件，`sha2` 校验脚本和资源，`rand` 用于生成 ID。 |
| [velto-ui](../../ui/Cargo.toml) | 桌面客户端 | egui 和 eframe 0.36.2 通过 wgpu 绘制工作区。客户端使用 Serde 和协议库。Windows 版用 `rfd` 打开文件对话框，用 `raw-window-handle` 和 `windows-sys` 设置窗口图标。 |
| [velto](../../cli/Cargo.toml) | 命令行与 MCP 标准输入输出桥接 | 两种模式共用协议库和 `serde_json`，由同一可执行文件提供。 |

[界面构建脚本](../../ui/build.rs)用 `image` 缩放图标，用 `winresource` 嵌入 Windows 资源。

## 音频、MIDI 与文件格式

- [音频图](ARCHITECTURE.zh.md)与[设备模块](../devices.zh.md)用 `cpal` 0.18.2 处理输入输出，用 `ringbuf` 构建有界队列，用 `triple_buffer` 交换播放计划和报告。引擎自带 [WAV 和 AIFF 写入器](../../engine/src/audio/export_format.rs)。
- `midly` 处理 [MIDI 文件](../../engine/src/midi.rs)。`midir` 连接[已批准的端口](../midi-ports.zh.md)，在 Windows 上使用 WinRT 后端。[SVG 曲线导入](../../engine/src/session/curve_io/svg.rs)使用 `roxmltree` 和 `svgtypes`。
- 在 Windows x64 上，引擎通过 `windows-sys` [查找 VST2、VST3 和 CLAP 模块](../plugin-discovery.zh.md)。隔离的[宿主工作进程](../plugin-host.zh.md)用 Rust 直接处理 VST2 和 CLAP。VST3 需要 C++ SDK 桥接库。

## 从启动脚本到首帧

在 Windows 上打开 PowerShell，从仓库根目录执行以下命令。启动脚本查找的是 `.exe` 文件。最后一行会打开随附示例供编辑，想保留原件可用 `-Project` 指向副本。

```powershell
cargo build --workspace --locked
.\tools\Start-Velto.ps1
```

1. [Start-Velto.ps1](../../tools/Start-Velto.ps1) 在 `target/debug` 查找三个程序。缺少任何一个就构建工作区。脚本只检查文件是否存在，改过源码后要主动构建。
2. [引擎](../../engine/src/main.rs)要求 `.velto` 文件已存在，设置路径以 `.json` 结尾。随后绑定本机回环端口并打开会话。启动脚本用命令行探测 `status`，确认探测成功且引擎仍在运行后才启动界面。即使工程原文或设置无效，探测仍可能成功。请查看 `get` 返回的 `result.document.error` 和 `result.settings_error`。
3. [界面](../../ui/src/main.rs)启动网络线程并绘制主窗口。分离面板在同一进程中使用独立的原生视口。没有音频设备也能编辑。播放、发往内部轨道的实时音符和监听会按需请求打开配置的输出设备。

## 配置与开发工具

启动脚本接受 `-Project`、`-Port` 和 `-Settings`。`-Actions` 指定受信清单。桌面默认提供设备控制。若要向其他客户端共享权限，`-MidiPorts` 指定端口，`-AllowAudioInput` 允许监听输入，`-AllowAudioRecording` 则同时允许输入和录音。用 `-MediaDir` 授权素材访问，用 `-Vst2Dir`、`-Vst3Dir` 或 `-ClapDir` 指定插件搜索目录。各项授权范围独立。传入的相对路径从调用目录解析，脚本根据自身位置查找随附示例与程序。关闭窗口后引擎仍在运行。在启动终端按 Ctrl+C 可以退出脚本并停止它启动的引擎。配置路径和超时请看[客户端连接](INTEGRATIONS.zh.md)。上述终端控制适用于普通启动。`-Managed` 和 `.veltopack` 接受 `-MediaDir` 和 `-Settings`，但不接受 `-Port`、`-Actions`、设备共享参数或插件搜索目录。

[Python 动作](../automation.zh.md)在独立的 Python 3.10 或更高版本进程中运行。[JavaScript SDK](../javascript.zh.md)使用 Node.js 22.13 及以上版本内置的 WebSocket，并附带 TypeScript 类型声明。桌面端本身无需这两种运行时。

通过 Cargo 运行 rustfmt 和 Rust 测试。端到端测试使用 Python 3.10 及以上版本的标准库。文档检查需要 [markdown-it-py](../../tools/requirements-docs.txt)。具体命令见[测试与验证](TESTING.zh.md)。

可选的[文档审查工具](../../.agents/skills/review-docs/references/tooling.zh.md)使用 Git、PowerShell 7、Node.js 22.13 或更新版本以及 npm。依赖和审查会话保存在各自工作树的 `tmp/review-docs/` 下。

## 核对构建配置

- [工作区构建配置](../../Cargo.toml)关闭开发构建的调试信息，并将引擎的开发构建优化级别设为 1。
- [文档工作流](../../.github/workflows/docs.yml)在 Ubuntu 上使用 Python 3.12。运行 `cargo tree --workspace --depth 1 --locked` 可核对当前工作区的 Rust 直接依赖版本。
