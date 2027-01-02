# 原生音频输入导致 CLAP 乐器被误判为效果器

[English](a8d52455-5468-4f79-9c86-62f89d686c8d-clap-instrument-inputs.md) | 中文

## 触发条件与原因

在 Windows 的 `a1cf89c4` 版本上，放置 Surge XT（`org.surge-synth-team.surge-xt`）并通过本机批准后，加载仍失败，返回 `case0239: CLAP effects with note inputs are unsupported`。扫描目录显示它是乐器。[端口检查逻辑](../../engine/src/plugins/host/clap/mod.rs)在读取首端口的主端口标记之前，就把音频输入数量大于零的设备一律判为效果器。仅凭报错无法确定该标记或输入的确切数量。

**缺陷。** 工作进程把原生缓冲区数组的长度和工程可路由的输入数混为一谈。根据 [CLAP 端口声明](https://github.com/free-audio/clap/blob/main/include/clap/ext/audio-ports.h)，如果存在主端口，它的索引必须为零。[处理接口约定](https://github.com/free-audio/clap/blob/main/include/clap/process.h)要求数组中每个声明的端口都有对应的元素。丢弃输入会违反这项约定，而将输入零视为已接线的主总线则可能把轨道音频送入乐器。

## 角色与路由

对于带音频输入的设备，[角色判定逻辑](../../engine/src/plugins/host/clap/ports.rs)仅在[工厂和实际实例](../../engine/src/plugins/clap.rs)对所选设备都明确声明乐器角色时，才允许它作为乐器加载。乐器仍需位于处理链首位，具有兼容的音符输入和主音频输出。若只有一方声明为乐器，宿主会拒绝加载。[带闲置音符输入的效果器](961bbfd8-9a91-4117-b122-505a09c25f5f-clap-effect-note-inputs.zh.md)保留原有音频路由。

[缓冲区规划逻辑](../../engine/src/plugins/host/clap/buffers.rs)会拒绝具有主音频输入或请求输入接线的乐器，并把每个非主输入计入辅助端口预算。每个原生声道使用独立的采样缓冲区，每个处理块开始时清零本块范围。工作进程向[布局检查逻辑](../../engine/src/plugins/host/ipc.rs)报告零个可路由输入，为[处理器](../../engine/src/plugins/host/clap/process.rs)保留原生端口数量和索引。稀疏输出路由保持不变。另见[稀疏插件总线的存储方式](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.zh.md)。

## 验证与待验项

Windows 探针核对锁定的 Surge XT 模块后成功退出，期间未激活插件或调用音频处理。两个描述符都只声明了乐器角色。输入 ID 32768 为立体声，标记为 0，与主输出 ID 1 配对。输出 2 和 3 也都是立体声。唯一的音符输入 ID 为 32，方言掩码为 7，首选值为 1。没有音符输出。

静态检查确认处理器从准备好的切片读取原生输入数量。[端口测试](../../engine/src/plugins/host/clap/tests.rs)复现了实测布局，检查独立声道缓冲区、稀疏返回、连续两个处理块的静音，以及对主输入、无效声明和输入接线的拒绝。[预算测试](../../engine/src/plugins/host/clap/buffers.rs)检查在分配内存前是否已计入首个静音端口。

Windows 集成验证使用 Rust 构建版本 `2da244ff` 和官方桥接库版本 `6b370eee`。CLAP 运行不依赖该桥接库。MCP 按锁定的指纹和类 ID 放置了全部 32 个 CLAP 设备。每次原生启动均通过本机 CLI 单独获得一次性批准。MCP 复查确认 32 个实例均在运行，随后全部成功停止并移除。

Surge XT（`case0239`）报告 `instrument: true`、`audio_inputs: 0` 和 `audio_outputs: 3`，其原生立体声输入未向工程路由开放。Vital 报告 `instrument: true`、`audio_inputs: 0` 和 `audio_outputs: 1`。30 个效果器均报告 `instrument: false` 和 `audio_inputs > 0`。本轮仅验证加载和端口布局，尚未验证播放和编辑器行为。

在 macOS 的 `2da244ff` 版本上，`cargo test --no-run` 成功编译了两个二进制目标的测试，工作区构建也通过。13 项 `clap_ports_` 测试、1 项 `clap_instance_role_` 测试和 1 项 `descriptor_role_` 测试全部通过。模拟的 Surge XT 布局保留了一个原生输入、零个可路由输入和三个输出，连续两个处理块的输入声道缓冲区均独立清零。macOS 验证未加载真实 CLAP 插件。
