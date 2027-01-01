# 固定总线映射导致插件无法按需接出高编号端口

[English](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.md) | 中文

## 需求变更与故障

用户必须能单独连接任意受支持的辅助总线，无需先连接前面的总线。例如，声明 64 个输出引脚的 VST2 乐器只需一路辅助返回，就能使用主输出和第 63、64 个引脚。尽管轨道只需一条发送，旧版工程仍会拒绝辅助输出 31。CLAP 则完全无法连接辅助总线。

工程把总线编号用作掩码位号。音频图和工作进程预留固定长度的数组，控件则根据格式推断可用端口。只放宽一处上限，其他检查仍会拦截。若改按工程中的最大编号分配空间，单条离线发送就可能决定实时缓冲区的大小。

## 分开处理编号、接线和存储空间

- [路由模块](../../protocol/src/routing.rs)分别将输入和输出方向的辅助总线正整数编号排序、去重。[音频图](../../engine/src/audio/graph.rs)在处理前将每条连接映射到紧凑排列的槽位。从总线 1 改接到总线 31，即使仍只占一个槽位，也需要新的工作进程。
- [工作进程通信](../../engine/src/plugins/host/ipc.rs)校验所选编号、映射大小和[环形缓冲区步长](../../engine/src/plugins/host/shared/ring.rs)。输入和输出数量对调后，总字节数可能不变。任一方向的步长不符都要拒绝。读完所有输入后才能复用槽位写入输出。每个环有 256 个槽位。每多接一条不同的辅助总线，对应方向的每个槽位就增加 1,024 字节，整块映射增加 256 KiB。环中只传输数值前缀和选中的采样平面。[数据包](../../engine/src/plugins/host/shared.rs)的向量及其指针留在各自进程内。
- 原生存储仍须计入未接线的端口。[VST2](../../engine/src/plugins/host/vst2/pins.rs) 为每个引脚保留独立缓冲区。[CLAP](../../engine/src/plugins/host/clap/buffers.rs) 将枚举序号映射到单声道或立体声缓冲区。[VST3 ABI 8](../../engine/src/plugins/host/native/bus_plan.h) 仅为接通的音频总线协商立体声，拒绝接通控制电压总线。各格式的原生预算和共享映射预算须分别核对。
- [选择器](../../ui/src/plugins/parts.rs)使用宿主报告的数量或匹配且扫描成功的 VST2 声明。布局未知时保留已有路由。示例中最后一对输出对应 OUT 32，与声部的 MIDI 通道编号无关。

## 验证与待验项

核对源码后确认，只接辅助输出 31 时，它映射到辅助槽位 0，主通路另行传递。[路由用例](../../protocol/src/routing/vst2.rs)和[音频图用例](../../engine/src/audio/graph.rs)覆盖高编号和共用槽位。用 `stereo_bus_metadata_` 检查映射不匹配和预算超限，用 [`clap_ports_`](../../engine/src/plugins/host/clap/tests.rs) 检查端口声明和音符输入选择，用 [`velto_vst3_bus_plan_test`](../../engine/src/plugins/host/native/bus_plan_test.cpp) 检查协商与隔离，用 [`sparse_mixer_`](../../ui/src/panels/routing.rs) 检查端口选择和布局变化。

在 Windows x64 上复测 `b18e3b20`（IPC 21）时，31 项定向测试全部通过，包括 13 项 VST2 引脚、布局和回调测试、7 项传输元数据测试、1 项音频图测试、1 项缓存拒绝记录测试、7 项路由测试及 2 项无头混音台测试。[引脚测试](../../engine/src/plugins/host/vst2/pins.rs)用正零和负零区分声道。对于零输入、128 路输出的乐器，辅助总线 32 和 63 只占两个返回槽位。全部 128 个输出引脚仍各有独立的缓冲区。

在同一构建上第二轮运行了 48 项 Rust 测试，覆盖工程寻址、权限、预览、撤销、音频图存储、CLAP 端口和工作进程校验，全部通过。其中 15 项与首轮重复，两轮共通过 64 项不同的测试。[音频图测试](../../engine/src/audio/graph.rs)中的三条发送只用了 `35` 和 `4294967295` 两个不同的输出地址，因此只占两个返回槽位。[共享乐器测试](../../engine/src/session/plugin_history/tests.rs)核对了 OUT 65537 与辅助地址 65536 的对应关系，以及预览、提交、撤销、重做和重新打开工程后的结果。工程地址合法时，仍须确认运行中的插件实际提供对应端口。

CLAP 专项的 15 项测试全部通过，其中包括 8 项端口测试。与前两轮重复的有 12 项，三轮共通过 67 项不同的 Rust 测试。CLAP 用[端口 ID](../../engine/src/plugins/host/clap/ports.rs) 标识声明，路由则使用枚举序号。[单声道与立体声混合测试](../../engine/src/plugins/host/clap/tests.rs)中，输入 `1, 257, 512` 和输出 `33, 1024` 只占数据包中的三个辅助槽位。[宿主](../../engine/src/plugins/host/clap/buffers.rs)先把输入复制到独立缓冲区，再复用槽位传回输出。测试还核对了未接线输入保持静音、每实例 64 MiB 的辅助缓冲预算，以及 CLAP Note 和 MIDI 1.0 各自的全部 16 个通道。

[修正状态断言](03d78613-2aa2-47b5-a5c9-7ca5d25c9a38-host-status-track-id.zh.md)后，跨进程通信和恢复专项的 30 项测试全部通过。其中 12 项与前几轮重复，四轮共通过 85 项不同的 Rust 测试。接入输入 `31` 和输出 `3, 63` 后，两个环合计增加 768 KiB，与接入输入 `1` 和输出 `1, 2` 相同。全部断开后，计算出的映射大小恢复到原值。[环形缓冲区测试](../../engine/src/plugins/host/shared/ring.rs)还检查了计数器回绕、双向步长对调和 64 MiB 映射上限。[无声工作进程测试](../../engine/src/plugins/host/ipc/tests.rs)确认，管道停滞后旧映射失效，新工作进程使用独立的映射名称。

Windows x64 Release [桥接库](../../engine/src/plugins/host/native/bridge.cpp)在启用和禁用 ARA 的两种配置下均构建成功。两份 DLL 的四个 ABI 8 必需导出均通过[启动器检查](../../tools/Velto-Bridge.ps1)。只有启用 ARA 的版本额外导出三个 ARA 入口。[打包测试](../../tools/test_velto_bridge.ps1)在 PowerShell 5.1 和 7 上均通过。

同一套独立的[总线规划测试](../../engine/src/plugins/host/native/bus_plan_test.cpp)在两个构建目录中均通过。测试模拟了 66 条音频输入总线和 258 条音频输出总线。辅助输入 `65` 和输出 `3, 257` 只占两个数据包槽位。未启用的输出 `256` 发生布局变化时，协商在激活任何总线之前就停止了。测试还区分了声明不完整、激活失败和单实例 64 MiB 预算耗尽。19 项 Rust 检查全部通过，涵盖[重启通知处理](../../engine/src/plugins/host/native/status_tests.rs)和[导出符号校验](../../engine/src/plugins/host/bridge.rs)。其中 3 项与前几轮重复，累计通过 101 项不同的 Rust 测试。

29 项无头界面测试和 6 项引擎测试全部通过。其中 8 项与前几轮重复，六项任务累计通过 128 项不同的 Rust 测试。在[混音台测试](../../ui/src/panels/routing.rs)中，输出总线数从 64 降至 32 后，草稿中选定的来源 `slot:63` 仍然可见，但无法用它新建发送。恢复到 64 后，选定 `bus:gate:31` 只发出一次 `edit_routing` 请求。[侧链测试](../../ui/src/patchbay/send_tests.rs)确认，运行时报告的总线数优先于身份匹配的 VST2 扫描数据，拖放到已消失的总线上不会修改工程。

本次未运行厂商插件。原生兼容性、大量声道下的实时开销及通过这些路由导出音频的效果仍待验证。

相关案例 · [VST2 布局被拒绝后处理器身份丢失](2efaac68-6c22-4f17-b527-6b6a7f52faff-vst2-layout-identity.zh.md) · [共享乐器返回与已有发送重复](2ec4b68c-4e20-4172-ab11-9e31fc4d0b6e-duplicate-instrument-return.zh.md)
