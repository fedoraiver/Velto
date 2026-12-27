# 技术栈与启动

[English](STACK.md) | 中文

[文档首页](../README.zh.md) · [模块地图](STRUCTURE.zh.md)

## Cargo 构建了什么

[工作区](../../Cargo.toml)采用 Rust 2024 和 Cargo 依赖解析器第 3 版。四个包继承版本号 `0.1.0`，都禁用了发布。Edition 指定语言规则，仓库没有固定编译器版本。使用近期稳定版工具链，并按 [Cargo.lock](../../Cargo.lock) 锁定的版本构建。

| 包 | 产物 | 直接依赖及用途 |
| --- | --- | --- |
| [velto-protocol](../../protocol/Cargo.toml) | 共用的 Rust 库 | `serde` 和 `serde_json` 处理数据及命令的序列化，`schemars` 为引擎的操作清单描述实时 MIDI 输入，`tungstenite` 通过 WebSocket 收发文本消息。 |
| [velto-engine](../../engine/Cargo.toml) | 工程服务进程 | 使用协议库、Serde、JSON 和 `tungstenite`。`schemars` 生成命令参数定义，`tempfile` 暂存待写文件，`cpal` 0.18.2 负责音频输出。`ringbuf` 为实时事件提供队列，`triple_buffer` 用于交换播放计划和报告。`midly` 处理 MIDI 文件。`sha2` 校验受信脚本的文件摘要，脚本由独立的 Python 3.10 及以上版本进程执行。 |
| [velto-ui](../../ui/Cargo.toml) | 桌面窗口 | egui 和 eframe 0.36.2 通过 wgpu 渲染原生窗口。Serde 和协议库传递偏好与快照。Windows 文件对话框使用 `rfd`。 |
| [velto](../../cli/Cargo.toml) | 命令行与 MCP 标准输入输出桥接 | 两种模式共用协议库和 `serde_json`，由同一可执行文件提供。 |

## 从启动脚本到首帧

在 Windows 上打开 PowerShell，从仓库根目录执行以下命令。启动脚本查找的是 `.exe` 文件。最后一行会打开随附示例供编辑，想保留原件可用 `-Project` 指向副本。

```powershell
cargo build --workspace --locked
.\tools\Start-Velto.ps1
```

1. [Start-Velto.ps1](../../tools/Start-Velto.ps1) 在 `target/debug` 查找三个程序。缺少任何一个就构建工作区。脚本只检查文件是否存在，改过源码后要主动构建。
2. [引擎](../../engine/src/main.rs)要求 `.velto` 文件已存在，设置路径以 `.json` 结尾。随后绑定本机回环端口并打开会话。启动脚本用命令行探测 `status`，确认探测成功且引擎仍在运行后才启动界面。即使工程原文或设置无效，探测仍可能成功。请查看 `get` 返回的 `result.document.error` 和 `result.settings_error`。
3. [界面](../../ui/src/main.rs)启动网络线程，创建主窗口并渲染 egui 面板。分离面板使用独立的原生窗口。载入有效编排后，首次调用 `play`、`note_on` 或 `chord` 会尝试打开默认输出设备。没有音频设备也能查看和编辑。

## 配置与开发工具

启动脚本接受 `-Project`、`-Port` 和 `-Settings`。传入的相对路径从调用目录解析，脚本根据自身位置查找随附示例与程序。关闭窗口后引擎仍在运行。在启动终端按 Ctrl+C 可以退出脚本并停止它启动的引擎。配置路径和超时请看[客户端连接](INTEGRATIONS.zh.md)。

通过 Cargo 运行 rustfmt 与 Rust 测试。端到端程序使用 Python 3.10 及以上版本的标准库。只有文档检查需要 [markdown-it-py](../../tools/requirements-docs.txt)。具体命令见[测试与验证](TESTING.zh.md)。

可选的[文档审查工具](../../.agents/skills/review-docs/references/tooling.zh.md)使用 Git、PowerShell 7、Node.js 22.13 或更新版本以及 npm。依赖和审查会话保存在各自工作树的 `tmp/review-docs/` 下。

## 核对构建配置

- [工作区构建配置](../../Cargo.toml)关闭开发构建的调试信息，并将引擎的开发构建优化级别设为 1。
- [文档工作流](../../.github/workflows/docs.yml)在 Ubuntu 上使用 Python 3.12。运行 `cargo tree --workspace --depth 1 --locked` 可核对当前工作区的 Rust 直接依赖版本。
