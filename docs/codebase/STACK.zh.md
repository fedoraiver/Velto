# 技术栈与启动

[English](STACK.md) | 中文

[文档首页](../README.zh.md) · [模块地图](STRUCTURE.zh.md)

## Cargo 构建了什么

[工作区](../../Cargo.toml)采用 Rust 2024 和 Cargo 依赖解析器第 3 版。所有包都继承版本号 `0.1.0`，并禁用发布。Edition 指定语言规则，仓库没有固定编译器版本。使用近期稳定版工具链，并按 [Cargo.lock](../../Cargo.lock) 锁定的版本构建。

| 包 | 产物 | 依赖与职责 |
| --- | --- | --- |
| [velto-protocol](../../protocol/Cargo.toml) | 共享 Rust 库 | `serde` 和 `serde_json` 处理请求与快照的序列化。`schemars` 描述曲线、设备和 MIDI 等输入。同步 WebSocket 客户端使用 `tungstenite`。 |
| [velto-manager](../../manager/Cargo.toml) | `velto-manager.exe` 管理本机会话 | 通过[管理器客户端](../../protocol/src/manager.rs)接收请求，按工程包查找会话，启动或复用配套引擎。 |
| [velto-engine](../../engine/Cargo.toml) | `velto-engine.exe` 运行一个工程会话 | `tungstenite` 接受本机连接，Serde 解析 `Command`，`schemars` 生成操作清单。`tempfile` 暂存待写文件，`sha2` 校验脚本和资源，`rand` 用于生成 ID。 |
| [velto-ui](../../ui/Cargo.toml) | `velto-gui.exe` 桌面客户端 | egui 和 eframe 0.36.2 通过 wgpu 绘制工作区。客户端使用 Serde 和协议库。Windows 版用 `rfd` 打开文件对话框，用 `raw-window-handle` 和 `windows-sys` 设置窗口图标。 |
| [velto](../../cli/Cargo.toml) | `velto-cli.exe` 命令行与 MCP 标准输入输出桥接 | 两种模式共用协议库和 `serde_json`，由同一可执行文件提供。 |

[界面构建脚本](../../ui/build.rs)用 `image` 缩放图标，用 `winresource` 嵌入 Windows 资源。

## 音频、MIDI 与文件格式

- [音频图](ARCHITECTURE.zh.md)与[设备模块](../devices.zh.md)用 `cpal` 0.18.2 处理输入输出，用 `ringbuf` 构建有界队列，用 `triple_buffer` 交换播放计划和报告。引擎自带 [WAV 和 AIFF 写入器](../../engine/src/audio/export_format.rs)。[压缩导出编码器](../../engine/src/audio/codecs.rs)使用 `rusty_mp3`、`flacenc`、`vorbis_rs` 和 `veloce-aac`。
- `midly` 处理 [MIDI 文件](../../engine/src/midi.rs)。`midir` 连接[已批准的端口](../midi-ports.zh.md)，在 Windows 上使用 WinRT 后端。[SVG 曲线导入](../../engine/src/session/curve_io/svg.rs)使用 `roxmltree` 和 `svgtypes`。
- 在 Windows x64 上，引擎通过 `windows-sys` [查找 VST2、VST3 和 CLAP 模块](../plugin-discovery.zh.md)。隔离的[宿主工作进程](../plugin-host.zh.md)用 Rust 直接处理 VST2 和 CLAP。VST3 需要 C++ SDK 桥接库。

## 从启动脚本到首帧

在 Windows 上打开 PowerShell，从仓库根目录运行启动脚本。默认打开可编辑的 Sketch 工程包。

```powershell
.\tools\Start-Velto.ps1
```

1. [Start-Velto.ps1](../../tools/Start-Velto.ps1) 调用 [Velto-Build.ps1](../../tools/Velto-Build.ps1)，按锁定依赖构建工作区，根据 Cargo 的输出找到四个可执行文件，并将它们一起部署到 `target/use`。`-UseExisting` 跳过构建，要求已有通过校验的部署。改动源码后请省略该参数。
2. 省略 `-Project` 时，启动脚本只在 `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack` 缺失时从[出厂包](../../assets/templates/Sketch.veltopack)复制，绝不覆盖已有副本。用 `-Project` 打开其他 `.veltopack`，或指定未使用的工程包路径并加上 `-Create` 新建。
3. 默认由 [Manager](../../manager/src/manager.rs) 处理带有 `desktop: true` 的 `open_session`，为工程包启动或复用引擎，返回会话 ID 和端口。新建时向[引擎](../../manager/src/manager/engine.rs)传入 `--create`。只有无窗口新建时显式指定 `claim_owner: true`，才会再传入 `--claim-owner`。
4. [界面](../../ui/src/main.rs)启动网络线程并绘制主窗口。分离面板在同一进程中使用独立的原生视口。没有音频设备也能编辑。播放、发往内部轨道的实时音符和监听会按需请求打开配置的输出设备。

双击部署后的 `velto-gui.exe` 会打开起始页，不弹出控制台。选定工程后，桌面端先运行同目录下的 `velto-manager.exe --build-info` 核对构建 ID，确认一致后再运行 `velto-manager.exe --request`。在 Windows 上，桌面端用 `CREATE_NO_WINDOW` 在后台执行这两次调用。

`--request` 从标准输入读取一行 JSON 请求，必要时启动 `velto-manager.exe --serve`，再将一行 JSON 响应写入标准输出。显式指定 `--port` 时，GUI 直连已有引擎。

## 配置与开发工具

传入的相对路径从调用目录解析。启动脚本根据自身位置查找程序和示例。两种启动方式都接受 `-Settings` 和 `-MediaDir`，分别指定设置文件和获准访问的外部素材目录。工程包内生成且归工程包所有的素材无需目录授权。

显式指定 `-Port` 可直连已有的 `.veltopack`。直连选项还包括指定受信清单的 `-Actions`，共享设备权限的 `-MidiPorts`、`-AllowAudioInput` 和 `-AllowAudioRecording`，以及指定插件搜索目录的 `-Vst2Dir`、`-Vst3Dir` 和 `-ClapDir`。各项授权范围独立。这些选项不能与 `-Managed` 或 `-Create` 合用。直连时在启动终端按 Ctrl+C 可停止引擎。设置路径和超时见[客户端连接](INTEGRATIONS.zh.md)。

[Python 动作](../automation.zh.md)在独立的 Python 3.10 或更高版本进程中运行。[JavaScript SDK](../javascript.zh.md)使用 Node.js 22.13 及以上版本内置的 WebSocket，并附带 TypeScript 类型声明。其 [Manager 客户端](../../tools/velto-js/manager.mjs)需要指定所选 `velto-manager.exe` 的绝对路径。桌面端本身无需这两种运行时。

通过 Cargo 运行 rustfmt 和 Rust 测试。端到端测试使用 Python 标准库，需要 Python 3.10 或更高版本。文档检查需要 [markdown-it-py](../../tools/requirements-docs.txt)。具体命令见[测试与验证](TESTING.zh.md)。

可选的[文档审查工具](../../.agents/skills/review-docs/references/tooling.zh.md)使用 Git、PowerShell 7、Node.js 22.13 或更新版本以及 npm。依赖和审查会话保存在各自工作树的 `tmp/review-docs/` 下。

## 核对构建配置

- [工作区构建配置](../../Cargo.toml)关闭开发构建的调试信息，并将引擎的开发构建优化级别设为 1。
- [文档工作流](../../.github/workflows/docs.yml)在 Ubuntu 上使用 Python 3.12。运行 `cargo tree --workspace --depth 1 --locked` 可核对当前工作区的 Rust 直接依赖版本。
