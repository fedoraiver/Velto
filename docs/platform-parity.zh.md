# Windows 与 Apple Silicon 工作流对齐

[English](platform-parity.md) | 中文

从首张表到“插件与片段编辑器”，各表记录的都是 MAC02 的基线情况。对应的提交为 `b18e3b20d9084111ae89d988eccbd90cf1047e7c`，文件树为 `91ec9d85627170e6fd07c89f2b00777a18bba965`。后续新增功能见“已集成工作流的检查”，当前行为请查阅[使用指南](guide.zh.md)。后续每轮比对时，两台机器都要检出同一份完整代码。仅通过选定的单元测试不会改变工作流的证据状态。

- **both** 表示两端都有历史证据，仅限表中所述范围。新一轮比对不能沿用历史结果。
- **shared** 表示两端共用代码，仍需在相同版本上核验工作流。
- **gap** 表示缺少平台实现或保护措施。选定测试只覆盖表中指出的环节。
- **vendor** 表示取决于兼容的第三方软硬件。
- **pending** 表示尚未进入共同文件树的工作，关联检查只覆盖现有行为。

每个检查名对应[用例清单](../tools/platform_parity_cases.py)中的一个完整 Rust 测试名。运行 `python tools/platform_parity.py` 可列出映射并检查遗漏，无需启动 Velto 或 Cargo。操作方法见[用户指南](guide.zh.md)和[工作室导览](studio.zh.md)。

## 构建、启动与切换工程

| 检查 | 任务 | 状态 | Windows 工作流 | 证据与边界 |
| --- | --- | --- | --- | --- |
| build | MAC02 | both | 在本机构建引擎和 GUI。 | [Apple Silicon 二进制](postmortem/0a49b5de-aab2-4041-abcc-dd8d8a364008-portable-snapshot-tags.zh.md)与下文的 Windows 构建有各自的记录。跨机器比对提交与文件树。 |
| direct | MAC01 | shared | 直接打开工程包，按端口连接，编辑、撤销和重做。 | 已观察到 [Mac GUI 中的修订号变化](postmortem/9f658bb2-da5e-4863-8a26-8a75d9423e2b-macos-direct-history.zh.md)。所选测试只检查启动参数。 |
| history | MAC01 | shared | 保存后重开，找到同一个 Git 头提交。 | [Mac 生产引擎用例](../engine/tests/macos_direct.rs)覆盖路径重定向与重试。此 CI 只检查临时仓库与目录。 |
| tags | MAC01 | shared | 标记、保留和恢复工程快照。 | 两端都要在访问 Git 前拒绝[保留名称](../engine/src/session/version_retention/tests.rs)。 |
| start | MAC03 | gap | 不指定端口启动，新建或打开工程包，重试或选择最近项目。 | [启动页](../ui/src/start_page.rs)依赖 Windows。请求失败应保留原选择。 |
| sessions | MAC03 | gap | 打开多个工程并复用对应会话。 | [Manager 服务](../manager/src/main.rs)依赖 Windows x64。检查工程包范围和本地授权。 |
| lifecycle | MAC03 | gap | 显示或关闭指定会话，包括无界面创建的会话。 | [端点核验](../protocol/src/manager.rs)与所有者身份声明需要原生实现。不得强制关闭。 |
| handoff | MAC03 | gap | 另存为后打开已确认的新包。保存副本时保留当前工程。 | [桌面交接](../ui/src/workbench/project_open/handoff.rs)需先经 Manager 核验身份，再切换工程。 |
| association | MAC11 | gap | 从文件管理器打开工程包，并尊重取消关联的选择。 | [Windows 注册](../tools/Velto-FileAssociation.ps1)在此版本中缺少对应的应用包机制。手动恢复须经确认。 |
| distribution | MAC11 | gap | 安装相互匹配的程序并启动桌面应用。 | [部署脚本](../tools/Velto-Deploy.ps1)面向 Windows。Mac 的 `.app` 打包、签名、安装和发布均未验证。 |

## 工作区、文件与历史

| 检查 | 任务 | 状态 | Windows 工作流 | 证据与边界 |
| --- | --- | --- | --- | --- |
| access | MAC04 | gap | 绑定参与者，限定音轨权限，撤销授权并跟随选择。 | [模拟参与者](../engine/src/session/participants/tests.rs)检查撤权。仍需原生对端身份核验。 |
| drafts | MAC04 | gap | 关闭时只保留或丢弃当前参与者的草稿。 | 在基线版本中，Windows 以外平台的[私有存储](../engine/src/session/draft_store/platform.rs)在生产环境中拒绝访问。测试使用临时存储。 |
| recovery | MAC04 | gap | 恢复中断的工作区或返回已保存版本。 | [Windows 恢复检查](postmortem/fc273f1b-bfc1-49ac-801a-47134331eeab-legacy-draft-recovery.zh.md)覆盖隔离。对话框不能授予发布权限。 |
| proposals | MAC04 | gap | 提交、更新、撤回和审阅草稿或事务提案。 | [审阅控件](../ui/src/collaboration.rs)使用当前授权。实际绑定仍依赖 Manager。 |
| merge | MAC04 | gap | 基于最新工程包同步或合并，不能只写入部分更改。 | [临时工程包](../engine/src/session/drafts/tests.rs)以模拟连接检查冲突和重试。 |
| revert | MAC04 | shared | 查看变更并撤回事务、单次更改或提交。 | [依赖和标识符](../ui/src/collaboration.rs)须与审阅时的版本一致。 |
| packages | MAC05 | shared | 保存便携副本，遵守工程身份规则并保留资源版本。 | [预览与确认](../engine/src/session/pack/tests.rs)的目标和授权必须一致。另需双向交换副本。 |
| collect | MAC05 | shared | 收集媒体，复制或链接原件，修复移动后的链接。 | [合成输入](../engine/src/session/collect/tests.rs)检查去重。原生链接和卷边界需另验。 |
| templates | MAC05 | shared | 保存模板并据此创建独立工程。 | [模板实例](../engine/src/templates.rs)须保留独立身份和历史。 |
| backup | MAC05 | shared | 列出备份并恢复为独立工程包。 | 即使源文本不变，[备份内容](../engine/src/session/backups/tests.rs)也要包含保护状态变化。 |
| resources | MAC05 | shared | 查找使用位置，复用版本并保护资源。 | [资源管理器](../ui/src/resources/tests.rs)等待引擎确认。 |
| purge | MAC05 | shared | 预览未使用的数据并确认清理，按需包含历史。 | 每次预览后，[删除历史](../ui/src/resources/purge.rs)都须单独确认。 |

## 编辑与导航

| 检查 | 任务 | 状态 | Windows 工作流 | 证据与边界 |
| --- | --- | --- | --- | --- |
| source | MAC05 | shared | 编辑源文本，校验更改，处理外部保存并安全撤销。 | [修订号及磁盘检查](../engine/src/edit/tests.rs)须保留未改动的文本并拒绝过期写入。 |
| language | MAC05 | shared | 对未保存的源文本使用补全、悬停提示与诊断。 | [UTF-8 偏移量](../protocol/src/source/tests.rs)以原草稿为准。 |
| arrange | MAC05 | shared | 选择、移动和复制音轨或片段实例，拆分片段。 | [跨轨拖动](../ui/src/arrangement/tests.rs)在松手时吸附并提交，保留源对象身份。 |
| notes | MAC05 | shared | 在钢琴卷帘中绘制和编辑音符、键位、力度与量化。 | [指针编辑](../ui/src/arrangement/piano.rs)须指向预期的音符和片段实例。 |
| ghosts | MAC05 | shared | 切换只读参考音符并跳转到来源。 | [双击跳转](../ui/src/arrangement/piano/ghost_notes/tests.rs)不能触发绘制、定位播放头或试听。 |
| clipboard | MAC05 | shared | 跨面板复制、剪切和粘贴音符。 | [模拟输入](../ui/src/workbench/note_clipboard/tests.rs)检查改键和文本焦点。原生剪贴板事件待验。 |
| steps | MAC05 | shared | 编辑步进网格并连续绘制。 | [笔画预览](../ui/src/steps.rs)应在一个事务中填入空步。 |
| tempo | MAC05 | shared | 敲击测速、预览并应用速度。 | [带时间戳的输入](../engine/src/automation/tap_tempo/tests.rs)用于检查单次撤销和写权限。 |
| meter | MAC05 | shared | 编辑速度渐变和拍号变化，换算位置。 | [时间映射](../ui/src/time_map.rs)将暂存编辑一次提交。 |
| grid | MAC05 | shared | 在工程编辑之间调整吸附和网格间距。 | [本地步骤](../ui/src/workbench/grid_history/tests.rs)须按操作顺序与工程撤销交错执行。 |
| zoom | MAC05 | shared | 用滚轮手势或手柄平移、适配和缩放视图。 | [拖动手柄](../ui/src/zoom/tests.rs)固定另一端。触控板事件传递待验。 |
| mix | MAC05 | shared | 选择通道条，静音或独奏，调节增益并移动混音台节点。 | [通道条控件](../ui/src/panels/mixer/tests.rs)作用于点击的通道，不受当前选择影响。 |
| routing | MAC05 | shared | 连接输出、发送、侧链和辅助返回。 | [拖动连线](../ui/src/patchbay/tests.rs)只能向有效目标提交一次。 |
| network | MAC05 | shared | 搭建并行链，保存和复用其拓扑。 | [图模板](../protocol/src/network/tests.rs)重建引用，同时保留路由和旁通状态。 |
| parameters | MAC05 | shared | 查看参数，修改数值并为上次调整创建自动化。 | [参数编辑](../engine/src/edit/parameter_tests.rs)保留源对象 ID 与历史。 |
| curves | MAC05 | shared | 绘制、链接、变换、量化或分离曲线。 | [预览、取消与提交](../engine/src/session/curves/tests.rs)遇到冲突时不能留下部分修改。 |
| transfer | MAC05 | shared | 导入形状、导出曲线和复用笔刷。 | [临时文件交换](../engine/src/session/curves/io_tests.rs)检查往返结果并拒绝覆盖。 |
| browse | MAC05 | gap | 浏览媒体或导出目标并重新链接源文件。 | [原生选择器](../ui/src/media.rs)限 Windows。测试检查重新链接请求。 |
| media | MAC05 | shared | 修剪、滑移、反转、淡化、伸缩及弯曲媒体片段。 | [弯曲边界](../ui/src/media/tests.rs)按两种时间坐标检查，无需解码文件。 |
| prepare | MAC05 | shared | 查看波形并明确准备或卸载媒体源。 | [模拟状态](../ui/src/media/tests/preparation.rs)检查归属和过期回复。此检查不含解码。 |

## 桌面与自动化

| 检查 | 任务 | 状态 | Windows 工作流 | 证据与边界 |
| --- | --- | --- | --- | --- |
| settings | MAC05 | shared | 搜索、保存和重载本地设置。 | [外部编辑](../engine/src/settings.rs)须阻止过期写入，不能产生工程历史。 |
| locale | MAC05 | shared | 在英文和简体中文之间切换。 | [资源加载](../ui/src/locale.rs)检查译文优先级。原生字体和输入法需另验。 |
| layout | MAC05 | shared | 停靠、分离、置顶、还原及重置窗口与面板。 | [布局往返](../ui/src/layout.rs)覆盖保存状态。窗口层级和模态拖动需原生验证。 |
| theme | MAC05 | shared | 自定义颜色、界面缩放和动画。 | [逐面板覆盖设置](../ui/src/theme.rs)重载后应保留。 |
| custom | MAC05 | shared | 创建自定义控件，分配动作、快捷键和菜单。 | [恢复面板](../ui/src/custom_panels/tests.rs)不能授予脚本访问权限。 |
| bindings | MAC05 | shared | 编辑预设、组合键序列、层和已清空的绑定。 | [预览](../protocol/src/keyboard/presets/tests.rs)尊重明确移除的绑定。各平台实体修饰键待验。 |
| pointer | MAC05 | shared | 按上下文改绑或清空鼠标动作。 | [目标](../protocol/src/mouse/tests.rs)须唯一并尊重移除操作。 |
| keyboard | MAC05 | shared | 用键盘层触发音符并释放原按键。 | [模拟键盘事件](../ui/src/keyboard/tests.rs)检查跨层和跨八度的释放归属。 |
| catalog | MAC05 | shared | 通过命令面板、脚本或 MCP 发现引擎命令。 | 按[命令模式](../engine/src/api.rs)构造的最小请求须能反序列化。Manager 内部命令仍为私有。 |
| clients | MAC05 | shared | 通过 WebSocket、CLI 和 MCP 查询会话并接收错误。 | [模拟转发](../cli/src/mcp.rs)保留错误。独立的真实客户端待验。 |
| events | MAC05 | shared | 订阅、筛选并续读变更事件。 | [分页](../engine/src/automation/events/tests.rs)须能越过被筛出的条目。 |
| automation | MAC05 | shared | 运行可信脚本，预览批量操作并合并为一次编辑。 | [批量操作冲突](../engine/src/edit/parameter_tests.rs)不能留下部分修改。此套件不启动 Python 和 Node 扩展。 |
| actions | MAC05 | shared | 安装扩展包，绑定动作并撤销访问。 | [清单绑定](../ui/src/extensions.rs)须遵循当前条件和撤权。扩展包安装待验。 |
| rust | MAC06 | shared | 用 Rust SDK 提交分组提案，使用 Wasm 或进程扩展。 | [协议测试](../sdk/rust/src/wire/tests.rs)覆盖组内回滚。可执行文件选择和打包需另验。 |
| native | MAC06 | gap | 加载本地批准的原生 Rust 扩展。 | [原生加载器](../engine/src/scripts/rust/native.rs)接受 Windows x64 DLL。Mac 需要对应构建和本地授权。 |

## 音频、MIDI 与导出

| 检查 | 任务 | 状态 | Windows 工作流 | 证据与边界 |
| --- | --- | --- | --- | --- |
| transport | MAC07 | shared | 播放、暂停、停止、移动播放头和使用节拍器。 | [拖动模拟](../ui/src/arrangement/tests/playhead_drag.rs)检查松手时只定位一次。未测播放或时钟精度。 |
| loop | MAC07 | shared | 设置、调整和重置循环范围。 | [循环带](../ui/src/arrangement/tests/mouse_bindings/ruler.rs)检查手柄归属和边界限制。 |
| realtime | MAC07 | gap | 协调前台、后台、休眠及独占实时设备的工程。 | [跨进程预留](../engine/src/session/realtime.rs)使用 Windows 互斥体。另一分支始终报告可用。 |
| devices | MAC07 | shared | 选择输入、输出、通道、采样率和缓冲区，明确请求重连。 | [端点元数据](../engine/src/audio/devices/tests.rs)须能排除有歧义或已变化的 ID。Core Audio 硬件待验。 |
| drivers | MAC07 | vendor | 通过合适的低延迟驱动使用设备。 | [可选 ASIO 支持](../engine/Cargo.toml)不提供 Mac 驱动。需另行确认设备与后端兼容性。 |
| input | MAC07 | gap | 启用输入并共享监听，保留原有录音权限归属。 | [模拟权限](../ui/src/devices/tests.rs)覆盖共享监听。原生输入许可和桌面身份核验待补。 |
| record | MAC07 | shared | 由持有录音权限的连接开始录音、指定插录范围、停止或取消录音。 | [请求检查](../ui/src/audio_recording.rs)覆盖归属和预备拍。未使用麦克风或录制文件。 |
| interrupt | MAC07 | shared | 流中断后保留恢复提示和选定路由。 | [模拟中断](../engine/src/session/devices/tests/lifetime.rs)检查重试，不产生或消费音频帧。 |
| ports | MAC07 | gap | 连接 MIDI 输入输出，监听、记住路由并重连。 | [自动访问](midi-ports.zh.md)需要已核验的桌面。Core MIDI 和拔插待验。 |
| learn | MAC07 | shared | 学习控制器分配并清空映射。 | [合成事件](../ui/src/midi_learn/tests.rs)检查过期事件流和焦点丢失。 |
| take | MAC07 | shared | 将音符和控制器变化录为一次编辑。 | [批量输入](../engine/src/session/recording/tests.rs)无需连接端口即可检查顺序与撤销。 |
| midi | MAC07 | shared | 导入和导出 MIDI 音符、控制信息、拍号及轨道名。 | [文件往返](../engine/src/midi.rs)覆盖合成样例。跨机器交换待验。 |
| freeze | MAC07 | shared | 合并片段，冻结乐器音轨并解冻。 | [工程包请求](../ui/src/media/tests/preparation.rs)覆盖冻结与解冻。未做离线处理或文件渲染。 |
| exports | MAC07 | shared | 排队、取消或重试混音、批量导出或对齐的 WAV 和 AIFF 分轨。 | [对话框模拟](../ui/src/exports.rs)检查输出请求。写入和比对音频文件需另行授权。 |

## 插件与片段编辑器

| 检查 | 任务 | 状态 | Windows 工作流 | 证据与边界 |
| --- | --- | --- | --- | --- |
| discover | MAC08 | gap | 选择文件夹，发现 VST2、VST3 和 CLAP 元数据。 | [默认路径和探测](../engine/src/plugins/mod.rs)依赖 Windows。测试只构造请求。 |
| scan | MAC08 | gap | 批准原生扫描，固定目标，取消或重试。 | [模拟票据](../ui/src/plugins/scan/tests.rs)验证取消操作的归属。仍缺原生探测工作进程。 |
| insert | MAC08 | shared | 添加、替换、重排、旁通或移除乐器及效果器。 | [放置操作](../ui/src/plugins/placement/tests.rs)核对身份、角色与修订号，不加载代码。 |
| parts | MAC08 | shared | 让多轨共享一个乐器并路由其额外输出。 | [离线状态](../engine/src/session/plugin_history/tests.rs)检查共享身份、受管返回与撤销。 |
| host | MAC08 | gap | 批准、启动、停止、重启处理器并隔离故障。 | [工作进程生命周期](../engine/src/plugins/host/mod.rs)需要 Mac 实现。模拟启动检查实例代次。 |
| state | MAC08 | gap | 编辑参数、捕获预设，关闭前审查未保存状态。 | [保存失败](../ui/src/wrapper/tests.rs)后仍须能访问编辑器。原生捕获与恢复待补。 |
| editor | MAC09 | gap | 显示、内嵌、分离、缩放、聚焦和关闭原生编辑器。 | [Windows 捕获](plugin-host.zh.md)和窗口身份检查需要 Mac 对应实现。CI 不捕获桌面。 |
| relay | MAC09 | gap | 只向可见且获准的编辑器传递鼠标、滚轮、文本和按键。 | [遮挡几何计算](../protocol/src/editor_surface.rs)可共用。平台事件传递与失焦需原生检查。 |
| ara | MAC10 | gap | 选择 ARA 候选项，经本地授权后打开一个片段。 | [片段身份](../engine/src/session/ara.rs)不能授予访问权。仍缺 Mac 文档工作进程。 |
| document | MAC10 | gap | 保存、旁通、移除和重开绑定的 ARA 文档。 | [编辑器模拟](../ui/src/wrapper/ara/tests.rs)覆盖拒绝编辑的情况。归档互通和授权处理须另验。 |
| checkpoint | MAC10 | shared | 等待 ARA 同步保存或移除，随后恢复客户端超时。 | [临时回环对端](../protocol/src/client_tests.rs)提供合成回复。不会启动原生编辑器。 |
| vendor | MAC08 | vendor | 重开包含 Mac 上可能缺失的处理器的工程。 | [离线身份和状态](plugin-history.zh.md)不能让 Mac 直接加载 Windows DLL。需要厂商提供兼容构建和状态格式。 |

## 已集成工作流的检查

每行对应一项回归。插件检查覆盖身份、授权或消息处理，尚未验证启动延迟、原生视图复用、GPU 共享及厂商插件行为。伸缩检查覆盖标记定位。导出检查覆盖请求和权限。音质与编码文件须另行验证。

| 检查 | 任务 | 状态 | Windows 工作流 | 证据与边界 |
| --- | --- | --- | --- | --- |
| midi_chain | MAC07/MD01 | shared | MIDI 效果器链 | [处理顺序、舍入与旁通](../protocol/src/midi_chain/tests.rs)。 |
| midi_console | MAC07/MD03 | shared | MIDI 控制台与 Mackie Control | [Mackie 控制条与数值边界的消息往返](../engine/src/session/midi_ports/console/protocol.rs)。 |
| retrospective | MAC07/DS03 | shared | 回溯 MIDI 恢复 | [缓冲上限与拒绝注入输入](../protocol/src/retrospective.rs)。 |
| score | MAC05/SC01 | shared | 五线谱编辑、打印与 MusicXML | [松开指针时只请求编辑一个音符实例，丢失指针时取消](../ui/src/score/tests.rs)。 |
| physical_routes | MAC07/AU10 | shared | 物理多通道输入和输出 | [拒绝重复分配通道和未绑定设备身份的输出](../engine/src/audio/devices/tests.rs)。 |
| transients | MAC07/AU13 | shared | 瞬态与切片位置 | [拒绝半开裁剪区间外的位置](../engine/src/session/media/transients/tests.rs)。 |
| levels | MAC07/MT01 | shared | 通道与主输出电平表 | [复位单个电平表并保留实时均方根值](../protocol/src/levels.rs)。 |
| vca | MAC05/RT20 | shared | VCA 编组 | [只恢复所辖行并拒绝过期编辑](../engine/src/session/changes/tests.rs)。 |
| mix_snapshots | MAC05/RT21 | shared | 混音快照 | [召回混音时保留路由、媒体和插件声明](../engine/src/session/mix_snapshots/tests.rs)。 |
| chain_presets | MAC08/P55 | shared | 完整插件链预设 | [默认映射为空，拒绝传入路径或信任标志](../protocol/src/chain_presets.rs)。 |
| parameter_macros | MAC05/C16 | shared | 参数宏控制 | [不加载插件即可核对实例和绑定身份](../engine/src/format/parameter_macros/tests.rs)。 |
| batch_relink | MAC05/PK63 | shared | 批量定位并重链缺失素材 | [在同一修订下撤权时清除过期预览](../ui/src/media/relink/tests.rs)。 |
| track_groups | MAC05/RT23 | shared | 轨道分组编辑 | [保持相对增益，任一成员越界时拒绝编辑](../engine/src/edit/track_groups/tests.rs)。 |
| versions | MAC05/U93 | shared | 轨道版本 | [切换版本时保留注释、CRLF 和隐藏引用](../engine/src/edit/track_versions/tests.rs)。 |
| session_view | MAC05/DS05 | shared | 片段矩阵 | [取消固定后恢复自动方向](../protocol/src/session_view.rs)。 |
| separation | MAC07/DS08 | vendor | UVR6 分轨分离 | [拒绝覆盖输出位置，默认保留原声](../protocol/src/separation.rs)。 |
| prewarm | MAC08/PW33 | gap | 预热工作进程 | [复用前检查原桌面连接](../engine/src/session/plugin_host.rs)。 |
| editor_events | MAC09/PW34 | shared | 编辑器状态事件 | [拒绝授权失效后迟到的就绪消息](../engine/src/session/plugin_host.rs)。 |
| editor_reuse | MAC09/PW35 | gap | 复用隐藏编辑器视图 | [重新打开后拒绝旧票据的取消请求](../engine/src/session/plugin_editor/tests.rs)。 |
| binary_identity | MAC08/PW36 | gap | 复核已加载模块 | [区分 VST2 类编号与模块指纹](../protocol/src/plugins.rs)。 |
| texture_stream | MAC09/PW37 | gap | 共享编辑器纹理 | [拒绝全零随机数或越界尺寸](../protocol/src/editor_surface.rs)。 |
| editor_trace | MAC09/PW38 | shared | 编辑器分阶段启动计时 | [嵌套作用域结束后恢复外层请求](../protocol/src/editor_timeline.rs)。 |
| plugin_trust | MAC08/PW39 | gap | 记住和撤销插件信任 | [按选中记录 ID 请求撤销信任](../ui/src/preferences/plugin_trust.rs)。 |
| stretch | MAC07/AU08 | shared | 05 · 变调、拉伸与 Warp | [变速、反向和 Warp 下的标记坐标](../engine/src/session/media/transients/tests.rs)。 |
| hosted_freeze | MAC07/F07 | vendor | 06 · 第三方插件冻结 | [冻结宿主插件前核对四项本地权限](../engine/src/session/participants/tests.rs)。 |
| expression | MAC05/C15 | shared | 16 · MPE 表情 | [各轴的取值范围与通道选择](../protocol/src/curves/tests.rs)。 |
| codecs | MAC07/EX06 | shared | 82 · MP3、FLAC、Ogg 和 AAC | [格式默认值、位深和 MP3 采样率](../engine/src/api.rs)。 |
| loudness | MAC07/EX07 | shared | 83 · LUFS 与真峰值 | [响度选项属于整个批次](../engine/src/api.rs)。 |
| realtime_export | MAC07/EX08 | shared | 87 · 实时导出 | [断开或重连后阻止发布旧任务](../engine/src/exports/realtime.rs)。 |
| modulation | MAC05/DS07 | shared | 94 · 模块化调制与互调 | [筛选后的通道遵循调度顺序](../engine/src/automation/context.rs)。 |

## 尚待集成的 Windows 增量

| 检查 | 任务 | 状态 | Windows 工作流 | 证据与边界 |
| --- | --- | --- | --- | --- |
| ports | MAC07/MD02 | pending | MIDI 插件输出路由 | 在[端口路由](../engine/src/session/midi_ports/mod.rs)中检查插件事件的归属与断连处理。 |
| learn | MAC07/MD04 | pending | 硬件控制器深度集成 | 在[映射测试](../ui/src/midi_learn/tests.rs)中加入专用控制器归属。 |
| record | MAC07/AU09 | pending | 多轨同时录音 | 在[录音归属](../ui/src/audio_recording.rs)基础上检查多轨同时启用或全部取消。 |
| take | MAC07/AU11 | pending | 循环录音与录音分层 | 为[录音处理](../engine/src/session/audio_recording.rs)增加每轮边界与取消测试。 |
| media | MAC07/AU12 | pending | 录音拼接 | 在[片段实例检查](../ui/src/media/tests.rs)中加入源保留和撤销。 |
| mix | MAC07/MT02 | pending | 实时响度 | 用合成[显示值](../ui/src/music_controls/display.rs)检查单位和复位。 |
| mix | MAC07/MT03 | pending | 实时频谱 | 检查频点对齐和过期的[显示数据](../ui/src/music_controls/display.rs)。 |
| mix | MAC07/MT04 | pending | 相位与立体声分析 | 在[显示用例](../ui/src/music_controls/display.rs)中检查左右声道身份。 |
| routing | MAC07/RT19 | pending | 独立控制室监听 | 在[路由](../protocol/src/routing.rs)检查中验证监听与混音隔离。 |
| routing | MAC07/RT22 | pending | 外部硬件效果器 | 模拟返回与设备缺失，检查[路由](../protocol/src/routing.rs)。 |
| exports | MAC07/EX09 | pending | 多格式同时导出 | 为[请求检查](../ui/src/exports.rs)增加各格式冲突和队列项。 |
| freeze | MAC07/F08 | pending | 原位渲染 | 仅用[合成媒体](../ui/src/media/tests/preparation.rs)检查替换和撤销。 |
| routing | MAC07/RT24 | pending | 空间音频与环绕声 | 用[路由元数据](../protocol/src/routing.rs)验证声道布局。 |

## 运行检查并解读结果

[Windows x64 构建记录](postmortem/2adf464d-293c-4943-a777-5d097607b91b-last-project-client.zh.md)与上文 Apple Silicon 构建记录仅证明先前的构建情况。[Windows ARA 回归记录](postmortem/fe0e2c57-f753-46d7-bba9-5a73101db36a-benchmark-dispatch-visibility.zh.md)也说明了为何检查需要编译示例。每轮比对都要使用干净的工作树、Git、Python 3.10 或更高版本、原生稳定版 Rust 和平台构建工具。测试任务使用全新的工作环境。

1. 在仓库根目录运行静态清单检查和[检查器离线测试](../tools/test_platform_parity.py)。

```sh
python tools/platform_parity.py
python tools/test_platform_parity.py
python tools/test_editor_parity.py
```

2. 在使用 MSVC 的 Windows x64 上运行第一条命令，在 Apple Silicon 上运行第二条。[运行脚本](../tools/platform_parity.py)检查操作系统、架构和 Rust 宿主。脚本按锁文件为该宿主构建整个工作区，并用 `--no-run` 编译测试。脚本只使用本次 Cargo 调用返回的测试可执行文件，按完整名称列出单元测试，核对每项结果和汇总。若缺少可执行文件、某个筛选条件没有匹配到测试，或工作树发生变化，本轮检查就会失败。出现跳过、重复或失败的测试也会导致本轮失败。

```sh
python tools/platform_parity.py --batch integration-42 --run windows-x64
python tools/platform_parity.py --batch integration-42 --run macos-arm64
```

3. 在检出被测提交的干净工作树中，将本轮两份报告放入 `target/platform-parity`。相对报告路径从调用者的工作目录解析。[CI 工作流](../.github/workflows/platform-parity.yml)自动检出同一事件对应的提交并传递两份报告。

```sh
python tools/platform_parity.py --batch integration-42 --compare target/platform-parity/windows-x64.json target/platform-parity/macos-arm64.json
```

每轮换用新的批次标识，两台机器和比对命令必须传入同一个值。示例用 `integration-42`，CI 使用运行编号和重试次数。即使提交相同，混用不同批次的结果也会失败。有效的两份报告必须包含原生构建、与当前检出版本一致的完整提交和文件树 ID、所有共同结果及各自的平台专属结果。Windows 另查盘符路径、目录授权、另存交接和 Manager 复用。macOS 另查托管恢复、输入顺序、Finder 交接、原生格式和设备身份等。仅在测试程序中找到用例不能证明执行过它，单端结果也不能证明两端一致。

请查看每份报告的 `scope`，了解哪些工作流尚未验证。原生界面交互、真实设备、插件、DSP、播放、实际渲染、安装和部署都需要另行验证。

## 双向交换编辑器样例

[编辑器检查](../tools/editor_parity_tests.py)单独启动临时引擎。仅在获准运行该流程的测试环境中使用。在两端以相同的 `--batch` 和不同的新路径分别运行 `--emit`。将每份 CRLF 工程包连同相邻的 `.veltopack.json` 复制到对端，保留文件名。在对端以相同批次运行 `--peer` 并传入收到的工程包路径。请在工作树外或被忽略的输出目录中存放样例。

元数据记录平台、提交、文件树、构建标识、引擎与 CLI 摘要及工程包摘要。检查拒绝同端样例、批次或版本不一致、构建信息不全及内容变化。没有 `--peer` 时只报告本机检查。每次接收仅验证一个方向，请分别保存两端的接收记录。

## 持续跟踪 Windows 变更

在[用例清单](../tools/platform_parity_cases.py)中为新增的引擎命令、桌面动作、面板、鼠标目标、键盘命令和 Manager 操作分配检查。静态检查双向比对声明与分配关系。它无法推断已有名称下的行为变化。此类变更需按工作流审阅，包括新增格式、权限、原生分支和依赖限制。

对于共同文件树以外的 Windows 变更，将编号加入 `FOLLOW_UPS`，并在两个语言版本中各加一条 `pending` 记录。选择相关的基线检查，说明缺少哪项回归测试。集成时保留任务编号，在 `COMMON` 中增加专用的完整测试名，更新证据并替换待集成记录。平台专属测试放在 `NATIVE` 中。标记 `both` 前，注明两个平台各自的结果和验证范围。审阅中英文版本并更新这对文档的翻译记录。
