# 在 macOS 上使用音频单元

[English](audio-units.md) | 中文

Velto 可在搭载 Apple 芯片的 Mac 上托管 AUv2 和 AUv3。通过 macOS 系统注册项选择乐器（`aumu`）、效果器（`aufx`）或音乐效果器（`aumf`）。在 Windows 上编辑并保存工程时，已有条目会离线保留。只有 macOS arm64 支持 Audio Unit 的查找、扫描、新建、放置、格式优先级和托管。请求启动前，请检查 `list_plugin_hosts` 中的 `formats.auv2` 和 `formats.auv3`。

## 发现、验证和运行

在[工作室](studio.zh.md)打开**设置 → 插件**，选择**查找插件**。在**待扫描**中核对注册项，选择**扫描**。等待扫描成功后再启动插件。下文说明如何通过 API 完成同一流程。

**只扫描和启动你信任的音频单元。** 验证和托管时，插件代码可能以你的 macOS 账户权限运行。独立工作进程可以隔离故障，但不提供沙箱保护。由引擎启动的桌面端使用已验证的连接。其他符合条件的本地 GUI 和 CLI 请求每次扫描和启动都需要授权。保存工程或缓存扫描结果不会授予权限。

1. 使用默认搜索范围请求 `discover_plugins`。此操作读取 [Apple 注册元数据](https://developer.apple.com/documentation/audiotoolbox/audio-components)，不会打开实例。若在启动时显式指定目录，发现范围仅限于文件形式的插件。音频单元不支持添加搜索目录。
2. 轮询 `list_plugins`，直到 `busy` 为 false。核对格式、名称、厂商、`cid` 和 `fingerprint`。`source: "module_info"` 表示该类仍需验证。`path` 字段存放注册标识，例如 `/AudioComponents/auv3/61756D756162436476656E64`，不能将它作为文件打开。
3. 将模块的 `id` 和 `fingerprint` 传给 `scan_plugin`。[探测进程](../engine/src/plugins/probe.rs)会请求 macOS 验证该注册项。确认 `scan.outcome` 为 `success` 且模块没有错误。匹配的成功缓存也有效。超时后可以主动重试，时限从 30 秒延长至 60 秒。
4. 使用 `edit_plugin_device` 放置该类。传入当前修订号，将 `action` 设为 `add`，指定目标轨道、格式、取自 `cid` 的 `class_id` 和指纹。乐器应放在源轨道的首个插槽。通过 `list_plugin_devices` 获取实例 ID 和新的修订号。
5. 对于已停止的实例，使用该修订号、实例 ID 和操作 `start` 请求 `control_plugin_host`。将 `isolated` 设为 true 可仅启动此设备。轮询 `list_plugin_hosts` 直到空闲，并核对运行代次。启动和停止不改变工程历史。导出需要单独授权。

[注册指纹](../engine/src/plugins/macos/registry.rs)对域标记、格式、类型、子类型、厂商、标志位、组件版本和名称计算 SHA-256。**指纹仅涵盖元数据。** 即使指纹不变，可执行代码也可能已更改。信任插件前，请独立核实安装来源。若注册项消失、变更或无法唯一确定，请重新发现并验证。类 ID 由三个非零的八位十六进制字段组成，依次表示类型、子类型和厂商。即使这些字段相同，格式仍能区分两个版本。注册标识为 `/AudioComponents/auv2/<CID>` 或 `/AudioComponents/auv3/<CID>`，请勿将其作为搜索目录传入。

## 音频、MIDI 和自动化

[Rust 宿主](../engine/src/plugins/host/audio_unit/mod.rs)通过 AudioToolbox 支持两个版本。对 AUv3 及要求异步创建的组件，宿主使用[异步实例化](https://developer.apple.com/documentation/audiotoolbox/audiocomponentinstantiate%28_%3A_%3A_%3A%29)，等待期间继续处理控制线程的运行循环。Velto 请求在进程外加载 AUv3，扩展的实际运行位置由 Apple 决定。

- 每条总线必须支持所选采样率下的单声道或立体声非交错 Float32 音频。宿主的输入和输出各最多支持 256 条总线，且必须有主输出。现有路由和内存限制仍然适用。乐器的音频输入为静音。效果器必须有主输入。
- [渲染器](../engine/src/plugins/host/audio_unit/render.rs)每块最多处理 128 帧。每个分段内，已路由的各输出共用采样时间戳。乐器和音乐效果器接收 MIDI 通道事件，包括通过共享 MPE 分配器传递的表情信息。时间不连续时，宿主会释放持音和踏板并复位音频单元。复位失败后停止处理。
- 请使用宿主提供的参数列表。以实例 `keys` 和十进制参数 ID `7` 为例，地址为 `plugin:keys:auv2_7` 或 `plugin:keys:auv3_7`。数值归一化到 0–1。宿主最多读取 4096 个全局 ID，在自动化变化处拆分渲染。仅标记为 `automatable` 的参数可使用曲线。音频单元的原生编辑器窗口和 ARA 暂不可用。

## 保存和恢复

当 `can_save_state` 为 true 时，使用操作 `save_state`、当前修订号、实例 ID 和运行代次请求 `control_plugin_host`。经验证的更改会在[工程历史](plugin-history.zh.md)中增加一步。宿主优先使用文档属性，必要时回退到[类信息](https://developer.apple.com/documentation/audiotoolbox/auaudiounit/fullstate)。保存的版本 1 组件属性列表最大为 64 MiB。宿主会拒绝控制器数据流、身份不匹配的预设和显式外部文件引用。恢复后必须回读一致。验证失败时请保留原有保存状态。

## 验证范围

[注册表测试](../engine/src/plugins/macos/registry.rs)、[模拟渲染测试](../engine/src/plugins/host/audio_unit/render/tests.rs)和[内存属性列表检查](../engine/src/plugins/host/audio_unit/state.rs)覆盖身份识别、安全拒绝、事件时序、路由、复位和状态。这些检查不涉及已安装组件、原生对话框、设备播放或扩展服务。
