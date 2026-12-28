# Velto

[English](README.md) | 中文

[文档首页](docs/README.zh.md) · [界面导览](docs/studio.zh.md) · [用户手册](docs/guide.zh.md) · [脚本与自动化](docs/automation.zh.md) · [模块地图](docs/codebase/STRUCTURE.zh.md)

Velto 是一个用 Rust 编写的数字音频工作站原型。整份工程保存在一个 UTF-8 文本文件里。你可以在编辑器里改音符和编排，也可以让 AI 通过 MCP 操作工程。图形界面、命令行和 MCP 连接同一个引擎，共享选区、播放位置和撤销记录。

## 在 Windows 上试用

首次构建需要近期稳定版 Rust 和 Cargo。编辑会直接写回打开的文件。在仓库根目录打开 PowerShell，运行以下命令，用 [Glass Tide](examples/Sketch.velto) 的临时副本和独立设置试用 Velto。

```powershell
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination "$demo.velto"
.\tools\Start-Velto.ps1 -Project "$demo.velto" -Settings "$demo.json"
```

脚本会构建缺少的程序，启动引擎和界面，并显示已打开的工程路径。用文本编辑器打开这个副本，把 `tempo 108` 改为 `tempo 120`，保存后就能看到界面顶部的 BPM 更新。省略 `-Project` 会打开示例原件。

如果默认端口 `47351` 被占用，请改用空闲端口。例如，给启动脚本加上 `-Port 47352`，并在每个命令行操作名或 `mcp` 子命令前加上 `--port 47352`。关闭窗口后引擎仍会运行，回到启动终端按 Ctrl+C 可停止它。

在另一个终端进入仓库根目录，试试用命令行把播放头移到第二小节。

```powershell
'{"beat":4}' | .\target\debug\velto.exe seek -
.\target\debug\velto.exe status
```

默认界面语言为英文。在 **Settings → Language** 切换简体中文。未指定 `-Settings` 时，语言偏好默认保存在本机的 `%APPDATA%\Velto\settings.json`。

## 开发与验证

```powershell
cargo build --workspace --locked
cargo test --workspace --locked
python .\tools\e2e.py --gui
```

端到端测试使用 Python 3.10 或更新版本，在临时工程中验证 GUI、CLI 和 MCP 的操作与状态同步。测试在内存中点击界面控件，无需声卡。

| 目录 | 内容 |
| --- | --- |
| [engine](engine/) | 工程解析、热重载、命令处理和合成器试听 |
| [protocol](protocol/) | 共享数据类型和 WebSocket 客户端 |
| [ui](ui/) | 可停靠的 egui 面板和 eframe 原生窗口 |
| [cli](cli/) | 命令行和 MCP stdio 服务 |
| [docs](docs/README.zh.md) | 界面操作、工程语法、架构与模块说明 |
| [assets](assets/) | 图标、字标和设计素材 |
| [tools](tools/) | 启动和验证脚本 |
| [examples](examples/) | 示例工程 |

可以在钢琴卷帘或步进编辑器编辑音符，在混音台设置轨道输出，也可以[分轨导出 WAV 或 AIFF](docs/export-formats.zh.md)。Velto 支持导入和导出 MIDI 文件，以及连接[已批准的 MIDI 端口](docs/midi-ports.zh.md)。可以将[已准备的输入录制](docs/devices.zh.md)为新的 WAV 文件，也可以[发现 VST3 插件](docs/plugin-discovery.zh.md)。目前暂不支持播放媒体片段或通过第三方插件播放。[开发约定](AGENTS.zh.md)介绍了双语文档的维护流程。安装文档检查依赖后，运行 `python .\tools\doc_sync.py` 即可检查全部文档。
