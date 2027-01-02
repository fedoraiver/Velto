# Velto 文档

[English](README.md) | 中文

[项目首页](../README.zh.md)

Velto 只打开和新建 `.veltopack` 工程。默认情况下，管理器会为每个工程包启动或复用一个引擎会话。[参与者](collaboration.zh.md)各有独立选区，也可以跟随桌面选区。直连会话的客户端共享选区。

## 从你想做的事开始

| 我想做什么 | 从哪篇读起 | 重点看什么 |
| --- | --- | --- |
| 第一次打开工程 | [快速上手](../README.zh.md) | 启动引擎和界面，修改速度，查看播放位置。 |
| 使用多个工程或与多个 Agent 协作 | [协作](collaboration.zh.md) | 打开会话、指定轨道权限及审核提案。 |
| 把工程移到另一台机器 | [工程包](project-packages.zh.md) | 选择直接复制或软链接素材，保存 `.veltopack`。 |
| 找到控件，了解操作影响 | [界面导览](studio.zh.md) | 跟着一个片段依次看编排区、钢琴卷帘、工程源码和操作面板。 |
| 用电脑键盘演奏 | [键盘与分层](keyboard.zh.md) | 切换层、映射物理按键和调整 MIDI 默认值。 |
| 监听或录制输入 | [音频设备](devices.zh.md) | 选择通道，为音轨准备输入，把录音保存为 WAV。 |
| 连接控制器 | [MIDI 端口](midi-ports.zh.md) | 查找并连接端口，选择路由，使用 MIDI 学习功能。 |
| 录制音符和控制消息 | [MIDI 录制](midi-recording.zh.md) | 选定要录入的片段，保存来自键盘或已连接输入端口的一次录制。 |
| 导出混音或分轨 | [导出格式](export-formats.zh.md) | 为整批文件选择立体声格式、采样率和扩展名。 |
| 在多个参数间复用曲线 | [曲线链接](curve-links.zh.md) · [曲线导入导出](curve-io.zh.md) | 共享曲线源，分别变换各个实例，导入和导出曲线形状。 |
| 预览曲线点的调整 | [量化](quantize.zh.md) | 使用协议分别吸附时间和数值，查看同拍冲突。 |
| 迁移或恢复工程 | [存储与恢复](codebase/INTEGRATIONS.zh.md) · [用户手册](guide.zh.md) | 保留资源和媒体原件，制作模板或从备份恢复。 |
| 在同一轨道试用不同编排 | [轨道版本](track-versions.zh.md) · [片段矩阵与五线谱](studio.zh.md) | 切换当前片段，或在其他视图中查看相同实例。 |
| 恢复或处理媒体 | [批量重链](batch-relink.zh.md) · [伸缩和 Warp](media-stretch.zh.md) · [分离](separation.zh.md) | 修复失效链接、调整时序或导入选中的分轨。 |
| 复用插件和控制器设置 | [插件链预设](chain-presets.zh.md) · [参数宏](parameter-macros.zh.md) · [音符表情](note-expression.zh.md) | 复核映射并将控制项绑定到稳定的目标。 |
| 导出前检查混音 | [物理路由](physical-routing.zh.md) · [电平表](level-meters.zh.md) · [调制和 VCA](modulation-vca.zh.md) | 核对通道分配、峰值保持和控制路径。 |
| 生成轨道或混音文件 | [冻结](hosted-freeze.zh.md) · [实时导出](realtime-export.zh.md) · [响度](export-loudness.zh.md) | 选择处理方式，在使用文件前确认任务完成。 |
| 查找已安装的 VST2、VST3 和 CLAP 模块 | [插件发现](plugin-discovery.zh.md) | 区分静态查找元数据和运行插件代码的原生扫描。 |
| 在搭载 Apple 芯片的 Mac 上查找和托管 Audio Unit | [AUv2 和 AUv3](audio-units.zh.md) | 验证注册项，放置设备并自动化参数。 |
| 保留离线插件快照 | [插件历史](plugin-history.zh.md) | 以模拟适配器为例，了解撤销、重做和复制时如何保留不透明状态。 |
| 编写工程或调用接口 | [用户手册](guide.zh.md) | 查工程语法、工程模板、操作参数和 MCP 配置。 |
| 用快捷键或 AI 执行脚本 | [脚本与自动化](automation.zh.md) | 授权本地脚本、读取选区并一次撤销整批编辑。 |
| 跟踪多个客户端的变更 | [事件订阅](events.zh.md) | 订阅事件、按来源筛选，并在历史截断后恢复。 |
| 自定义插件控制 | [适配器](adapters.zh.md) | 注册本地适配器，用离线示例检查版本匹配和权限。 |
| 评估插件隔离方案 | [VST2、VST3 和 CLAP 宿主](plugin-host.zh.md) | 不加载插件即可检查超时处理和进程重启。 |
| 管理受信脚本和宏 | [本地扩展包](packages.zh.md) | 检查权限和文件摘要，安装、升级或停用扩展包。 |
| 编写 Node.js 客户端 | [JavaScript SDK](javascript.zh.md) | 在本机会话中查询选区、预览事务并订阅事件。 |
| 测量非音频代码 | [插桩覆盖率](coverage.zh.md) · [性能测试](performance.zh.md) · [界面基准测试](gui-benchmark.zh.md) | 核对覆盖率、比较性能、解读模拟界面操作的测量结果。 |
| 查某项功能的实现 | [模块地图](codebase/STRUCTURE.zh.md) | 找到负责这项功能的 Rust 文件、关键符号和配套工具。 |
| 理解一次编辑怎样影响声音 | [运行架构](codebase/ARCHITECTURE.zh.md) | 追踪一次静音点击、外部保存、撤销和音频播放。 |

## 各部分如何协作

启动器默认打开 `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack` 下的 [Sketch 出厂工程包](../assets/templates/Sketch.veltopack)副本。[Media](../examples/Media.veltopack) 包含静音占位素材。[FL Studio](../examples/FL-Studio.veltopack) 将三条乐器声部映射保存在包内。[Controls](../examples/adapters/controls/Controls.veltopack)、[Editor](../examples/adapters/editor/Editor.veltopack) 和 [Offline](../examples/adapters/offline/Offline.veltopack) 的状态资源也在各自的工程包内。

```text
velto-gui ────────────────────────┐                                   ┌── .veltopack + workspace
velto-cli ────────────────────────┤                                   ├── settings, templates, backups
Node.js SDK ──────────────────────┼── WebSocket /v1 ── velto-engine ──┼── CPAL / midir
AI host ─ stdio ─ velto-cli mcp ──┘                                   └── trusted Python worker
```

[Cargo 工作区](codebase/STACK.zh.md)构建四个程序，以及用于通信协议和本机服务的共享库。桌面端在本地保留草稿，关闭窗口不会保存工程包。Node.js SDK 可以通过 `velto-manager` 查找会话，再用 WebSocket 连接。引擎检查已批准的脚本在独立 Python 进程中提出的改动。

修改速度会更新工作副本中的**工程**，并增加一步撤销记录。用 `save_package` 将改动写回工程包。移动播放头只改变**运行中的会话**，切换语言会更新**本机设置文件**。后两者都不影响工程历史。

## 开发时按需查阅

| 问题 | 文档 |
| --- | --- |
| 要构建哪些程序，各个依赖负责什么？ | [技术栈与启动](codebase/STACK.zh.md) |
| 怎么接入客户端，怎样读懂失败响应？ | [客户端连接与存储](codebase/INTEGRATIONS.zh.md) |
| 新操作、语法规则或控件应该改在哪里？ | [修改功能的路径](codebase/CONVENTIONS.zh.md) |
| 哪项测试能验证我的改动？ | [测试与验证](codebase/TESTING.zh.md) |
| 为什么草稿不能保存、片段没声音或会话没有更新？ | [限制与排查](codebase/CONCERNS.zh.md) |
| 这次改动涉及哪些术语、实现和已确认的决策？ | [领域术语与决策](domain.zh.md) |
| 什么时候该开 Issue，英文 PR 应该写什么？ | [Issue 和 PR 跟踪流程](issue-tracker.zh.md) |
| 下一步由谁处理，何时可以提交评审？ | [分诊标签映射](triage-labels.zh.md) |
| 怎样同步维护中英文文档？ | [开发约定](../AGENTS.zh.md) |
| 怎样核实事实、链接、译文和审查覆盖范围？ | [文档审查](../.agents/skills/review-docs/SKILL.zh.md) |
