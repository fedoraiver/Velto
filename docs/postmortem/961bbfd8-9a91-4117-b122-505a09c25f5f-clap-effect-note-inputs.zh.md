# 声明了闲置音符输入的 CLAP 效果器无法加载

[English](961bbfd8-9a91-4117-b122-505a09c25f5f-clap-effect-note-inputs.md) | 中文

## 触发条件与需求

在 Windows 的 `a1cf89c4` 版本上，`case0211` 至 `case0235` 之间有 24 次获批的 CLAP 启动返回 `CLAP effects with note inputs are unsupported`。其中包括 FabFilter Pro-L 2、Pro-Q 4 和 Riverflux RF-73 EQ、RF-738 STRIP、RF-750 EQ。错误发生在播放之前。

**需求变更。** 宿主原来拒绝所有声明音符输入的效果器。现在允许音频效果器声明闲置的音符输入，并保留主音频输入和侧链路由。此次变更不会向效果器发送音符。

## 原因与修复

[音符端口选择逻辑](../../engine/src/plugins/host/clap/ports.rs)会拒绝音符输入数量非零的所有效果器。如果直接为它们选定音符目标，[实例检查](../../engine/src/plugins/host/clap/mod.rs)就会将其报告为乐器，[处理器](../../engine/src/plugins/host/clap/process.rs)也会向其发送轨道音符。

工作进程先核对所选的[工厂和实例描述符](../../engine/src/plugins/clap.rs)，再确定角色。明确声明为效果器的设备必须有主音频输入。如果带音频输入的设备只有一方声明为乐器，宿主会拒绝加载，避免把它当成效果器。工作进程检查音符输入数量、每条记录能否读取、端口 ID 和方言掩码，仅为乐器选择音符目标。宿主仍不支持音符输出。

## 验证与待验项

静态核对确认了启动日志中的原始拒绝路径。未选定目标时，处理器会跳过音符、表情和 MIDI 事件的生成，参数事件仍单独处理。[端口测试](../../engine/src/plugins/host/clap/tests.rs)覆盖首级和后续级的效果器、主输入与侧链各自的采样值、无效声明及角色冲突。[描述符测试](../../engine/src/plugins/clap.rs)检查 ID 精确匹配和版本。

Windows 集成验证使用 Rust 构建版本 `2da244ff`，官方桥接库版本为 `6b370eee`，CLAP 运行不依赖该桥接库。MCP 按锁定的指纹和类 ID 放置了全部 32 个 CLAP 设备。每次原生启动均通过本机 CLI 单独获得一次性批准。MCP 复查确认 32 个实例均在运行，随后全部成功停止并移除。

30 个效果器均报告 `instrument: false` 和 `audio_inputs > 0`。Pro-L 2 和 Pro-Q 4 各报告两条输入总线和一条输出总线。[两个乐器](a8d52455-5468-4f79-9c86-62f89d686c8d-clap-instrument-inputs.zh.md)都保留了乐器角色。本轮未测试播放或编辑器，尚未验证已安装效果器实际处理音频时的路由和事件传递。

在 macOS 的 `2da244ff` 版本上，`cargo test --no-run` 成功编译了两个二进制目标的测试，工作区构建也通过。13 项 `clap_ports_` 测试、1 项 `clap_instance_role_` 测试和 1 项 `descriptor_role_` 测试全部通过。macOS 验证未加载真实 CLAP 插件。
