# 为 Velto 选择 VST3 宿主

[English](plugin-host.md) | 中文

在 Windows x64 上，**建议由 Rust 工作进程通过小型 C ABI 调用 [Steinberg VST3 SDK 3.8.1](https://steinbergmedia.github.io/vst3_dev_portal/pages/Versions/Version%2B3.8.1.html)**。调度、权限、故障恢复和工程状态由 Velto 管理。这是一份设计建议。[控制协议验证工具](../tools/vst_contract.py)只检查消息的有效期。本次没有构建这两种后端，也没有用插件测试它们。

## 为什么分块边界决定选型

[Graph](../engine/src/audio/graph.rs) 定义了 `BLOCK = 128`。[Device::write 和 Playback::mix](../engine/src/audio.rs) 可能把一次设备回调分成多块，遇到循环点或工程末尾还会继续切分。例如，一段 128 帧的区间在第 96 帧结束后回到循环起点，就有**两个起始位置**。前 96 帧沿用原位置，后 32 帧从循环起点开始，事件偏移量也要重新计算。

| 问题 | [plughost 0.7.0](https://github.com/emulette/plughost/blob/v0.7.0/README.md) | SDK 3.8.1 配合 Velto 工作进程 |
| --- | --- | --- |
| 能否直接先提交 96 帧再提交 32 帧？ | [RealtimeEndpoint](https://docs.rs/plughost/0.7.0/plughost/struct.RealtimeEndpoint.html) 要求每次调用使用固定帧数。长度不符会触发回退和重新同步。同步分块接口只能在回调之外使用。 | 接口允许。[Steinberg 区分了](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Processing.html)激活期间固定的帧数上限与每次调用的 `numSamples`。可按 128 帧上限准备，两次分别提交各自的长度和上下文。 |
| 谁负责隔离插件链？ | 每条 [Chain](https://docs.rs/plughost/0.7.0/plughost/struct.Chain.html) 独占一个辅助进程。拆成多条链就能隔离其中一个插件。实时端点使用[共享内存](https://github.com/emulette/plughost/blob/v0.7.0/crates/plughost-core/src/ipc/shared/realtime.rs)，来不及处理时直接回退，无需等待。 | Velto 要负责进程监管、内存映射、截止时间和回退。默认整条链共用一个工作进程，按需为单个实例分配独立进程。 |
| 如何计算延迟？ | `start_realtime` 返回链本身的延迟加上 `latency × quantum` 帧。连续集中提交多块时，需要预留足够的块数。[Transport](https://docs.rs/plughost/0.7.0/plughost/struct.Transport.html) 描述块的起始位置，循环跳转由调用方处理。 | Velto 可以按连续帧区间调度，无须依赖一次回调切出了多少片段。每次跨进程仍有时间开销。 |
| 发生故障或时序变化后能保留什么？ | 在进程正常时获取 `snapshot`。`recover_realtime` 把端点迁移到新辅助进程。未保存的状态可能丢失。收到 VST3 延迟变更通知后，必须显式重新同步才会采用新延迟。 | Velto 要恢复两份状态流、拒绝过期结果并替换已完成延迟补偿的图。这样实时与导出工作进程能复用同一套恢复策略。 |
| 编辑器提供哪些能力？ | 辅助进程自行打开窗口、调整大小，并可报告 HWND。[Windows 实现](https://github.com/emulette/plughost/blob/v0.7.0/crates/plughost-helper/src/editor/windows.rs)处理显示器 DPI 变化。 | Velto 负责原生窗口、消息循环、焦点、DPI 和资源释放。 |

plughost 能节省大量工作，也支持 CLAP。把这两个片段拼成一个固定块会隐藏第二个播放位置。每次遇到短块都补齐则会让插件状态多推进若干帧。如果适配层能保留跳转点、限制集中提交时的额外延迟，并在恢复时避免阻塞回调，可以重新考虑 plughost。即使在同步工作进程外再加一层队列，仍需自行制定调度和故障处理策略。

## 把原生接口限制在工作进程内

由独立且受信的扫描进程发现插件。启动前，根据扫描结果确定处理器类 ID 和选定模块。默认每条有序链分配一个工作进程。要隔离 A → B → C 中的 B，就拆成三个进程，把三段延迟全部计入预算。发生故障后，未受影响的链应继续运行。引擎、界面和脚本工作进程都不得加载插件代码。

例如，在 48 kHz 下配置为提前两个 128 帧的块提交，一个工作进程会增加 256 帧（5.33 毫秒）延迟，串联三个则会增加 768 帧（16 毫秒），还要另加插件自身的延迟。这是根据调度参数推算的结果。实际需要的调度余量和未按时完成的次数仍需测量。

Rust 工作进程调用带版本号的 C 函数表。传递结构体大小、固定位宽的计数、不透明的本地句柄，以及由调用方持有、容量和生命周期明确的内存区间。SDK 指针、内存分配、引用计数和异常处理都留在 C++ 内部。返回状态码和长度受限的诊断信息。两侧都要校验数据布局。不得把句柄、指针或 C++ 对象作为协议数据发送。

| 工作进程调用组 | 输入和结果 |
| --- | --- |
| 创建、配置、释放 | 解析已获授权的类，协商总线、采样格式、采样率（Hz）、最大帧数和模式。返回本地句柄与各项上限，或在激活前报告失败。停止处理后由持有资源的线程释放。 |
| 状态、参数、视图 | 在主线程交换大小受限的状态数据、参数元数据和编辑手势。在本进程内挂接或移除视图。明确报告不支持或状态无效的错误。 |
| 处理 | 工作进程的处理线程在单次调用内借用准备好的缓冲区、事件和参数区间、帧数及上下文。报告有上限的输出计数和状态。调用结束后不得保留借用的指针。 |

## 分开控制通道和实时通道

1. 引擎检查本地用户对目标模块的扫描和加载授权，重启及导出时也要检查。另行核对调用方的动作权限和 MCP 可见性。[脚本权限](automation.zh.md)和进程隔离都无法为原生代码提供安全沙箱。工程、预设、模板、布局和脚本均无权批准模块。预览不得触发原生插件的副作用。
2. 通过私有控制通道协商版本和容量，传递生命周期、状态、编辑器请求和诊断信息。每个请求都对应会话端点、代次和序号。切换工程或开始新的导出尝试时，分配新的端点标识。跳转或替换计划时，先使未完成的工作失效，再发布新计划。拒绝过期回复和旧进程的退出通知。新进程不得复用仍在使用的映射。
3. 激活前为两个方向分别预分配有界的单生产者、单消费者环形队列。使用已确认能跨进程工作的原子操作，以 release 顺序发布写完的槽位，以 acquire 顺序读取。使用前核对代次、连续流帧区间、计数和偏移量是否符合本地限制。为短片段预留足够的描述符。循环跳转会改变工程时间，连续流的帧计数仍然递增。
4. 回调对每个片段只尝试提交一次，只读取当前到期的输出区间。限制每次回调的工作量。回调内不得等待、自旋、分配内存、执行控制通道 I/O 或回收映射。输入队列已满时，将相应区间标记为缺失。输出缺失或迟到时，效果器返回已对齐延迟的干声，乐器返回静音。丢弃过期结果，标记中断并统计未按时完成的次数。为音符释放预留容量。由控制线程重新同步，并在所有使用方脱离后回收旧映射。
5. 进程退出、控制数据异常、到达截止时间或授权撤销时，先让当前代次失效。解除编辑器绑定，停止受影响的进程并报告故障。重新核对授权，在新代次中恢复已确认的检查点后才能启用。避免重放未获确认的编辑。限制重试次数，恢复失败后保留已旁通的占位实例和手动重试入口。故障和重启不修改工程，也不增加撤销步骤。

## 对接实例身份、参数和编辑器

内置设备和第三方设备共用工程的身份模型。格式和处理器类 ID 标识类型。实例移动时保留 ID，复制时获得新 ID。链内索引、路径和工作进程代次都是临时信息。把不透明的组件与控制器快照存为独立的不可变资源，通过工程相对路径引用，避免占用[工程文本的 4 MiB 限额](../engine/src/format.rs)。撤销、模板、副本、缺失插件和排队中的导出都要保留所需引用。先恢复组件状态，再通过 `setComponentState` 将其传给[控制器](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IEditController.html)，最后恢复控制器自身已保存的状态（如有）。

将实例 ID 和原生 [ParamID](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ParameterInfo.html) 映射到统一参数接口。保留 [0, 1] 范围内的归一化值、原生显示文本、单位、步数、只读和可自动化标志。原生编辑手势与内置控件都通过同一套检查修订号的[会话编辑操作](../engine/src/session.rs)提交，一次完成的手势对应一个撤销步骤。避免把回传的更新再次提交。通过[命令目录](../engine/src/api.rs)向面板、GUI、CLI、MCP 和脚本提供获准的操作。应用内置通用控件和恢复操作。

在工作进程的 UI 线程创建支持按显示器感知 DPI 的浮动窗口。检查 `kPlatformTypeHWND`，设置宿主框架，将 [IPlugView](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugView.html) 挂接到本进程的 HWND。处理消息并转发焦点变化。遵守尺寸约束。如果 `resizeView` 改变了尺寸，在同一调用栈内调用 `onSize`。Windows 视图矩形使用物理像素。挂接时和收到 [WM_DPICHANGED](https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged) 时，通过[内容缩放接口](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugViewContentScaleSupport.html)提供 DPI / 96 的比例。应用系统建议的外框尺寸时避免再次缩放插件矩形。关闭时调用 `removed`，解除框架绑定并释放视图。原生视图失败时保留通用控件。

## 对齐时间、路由和导出

复用 [Project::seconds_per_beat 和 Project::routing](../protocol/src/lib.rs)。拍号分母为 `d` 时，按 `beat × 4 / d` 将工程拍数换算为四分音符数。6/8 拍的一小节有六个工程拍，相当于三个四分音符。以四分音符为单位的速度保持不变。按每个片段的首个输入帧填写 [ProcessContext](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ProcessContext.html)，包括采样率、工程采样位置、走带状态、速度、拍号、音乐位置、小节起点和循环边界。只为已知字段设置有效位。把事件和自动化偏移量换算到片段内的 `[0, numSamples)` 区间。

为每个工作进程设置以帧为单位的固定流水线延迟，覆盖允许单次回调集中提交的最大帧数，并留出调度余量。一次 256 帧的回调可能在辅助进程开始运行前就提交两块 128 帧的数据。只提前一块无法覆盖这种情况。按图的顺序，在每个求和点把输入路径对齐到最晚到达时间，再分别加上节点[报告的延迟](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IAudioProcessor.html)和每个工作进程的延迟，各计一次。旁通和侧链路径也要参与。收到 `restartComponent(kLatencyChanged)` 后，在控制侧重新查询、准备新补偿方案并在块边界切换计划。总线布局变化时也要在激活前重新校验。

扩展[导出队列](../engine/src/exports.rs)的快照，固定所需的状态资源。为每个任务 ID 和每次尝试分配独立的离线工作进程。沿用 [WAV 工作线程](../engine/src/audio/wav.rs)的原始可听掩码、分轨路由和绝对帧区间。离线处理可以等待，但必须支持取消并设置截止时间。单独计算离线路径的实际延迟，通过预滚和裁剪对齐分轨。默认保持请求的长度。明确要求包含尾音时，对有限和无限尾音统一应用批次时长上限。工作进程失联或出现无法处理的延迟变化时，在发布文件前将任务标记为失败。保留取消和禁止覆盖已有文件的检查。

## 构建与分发

固定 [SDK 3.8.1 build 84](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/README.md) 及其递归子模块版本。仅在构建可选工作进程时提供已验证的 SDK 根目录。使用 [CMake 3.25 或更高版本](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/CMakeLists.txt)，将 `sdk_hosting` 链入桥接层，关闭示例和 VSTGUI，确保 MSVC x64、运行库及构建配置与 Rust 目标匹配。普通构建不依赖 SDK。将版本匹配的工作进程和协议一起打包。其他平台需要各自的模块加载器、窗口集成和验证。暂缓 x86 桥接和 VST2。

[SDK 使用 MIT 许可](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/LICENSE.txt)。分发副本或实质性部分时保留版权和许可声明。商标规则须另行核对，[VST2 授权](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Licensing.html)也需独立评估。[plughost 和辅助程序](https://github.com/emulette/plughost/blob/v0.7.0/README.md)要求版本一致，使用 Rust 1.92 或更高版本，可从 MIT 和 Apache-2.0 中选择一种许可。分发辅助程序时，附上适用的 SDK 头文件和依赖项声明。两条路线都不提供分发第三方插件的权利。

## 复现控制协议检查

在仓库根目录使用 Python 3.10 或更高版本运行。[验证工具](../tools/vst_contract.py)和[测试](../tools/vst_contract_tests.py)只使用标准库。

```powershell
python -B tools/vst_contract.py
python -B -m unittest discover -s tools -p vst_contract_tests.py -v
```

验证工具先后启动两个 Python 进程，各用独立的私有管道。28 字节的回显消息包含 `VCT1` 和三个小端无符号 64 位字段，分别表示端点标识、代次和序号。序号零用于确认启动。首个进程故意不回答下一条请求。到达 50 毫秒的截止时间后，控制端使该代次失效。经授权重启一次后，即使序号重复，重放旧消息也必须失败。只有当前进程的回显能完成请求。检查失败时以非零状态退出。

测试注入时间和授权决定，检查恰好到达截止时间、管道断开、旧进程退出、重复消息、异常帧、撤销授权和只允许重启一次的限制。这些是验证工具的设置。检查结果不能证明插件兼容性或实时性能。原生构建、状态往返、共享内存顺序与时序、跨显示器编辑器行为、实际延迟、音频和导出仍待验证。
