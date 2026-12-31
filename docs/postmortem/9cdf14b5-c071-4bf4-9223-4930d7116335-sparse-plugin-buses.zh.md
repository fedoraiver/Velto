# 固定总线映射导致插件无法按需接出高编号端口

[English](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.md) | 中文

## 需求变更与故障

新需求是可以单独连接任意受支持的辅助总线，前面的各路可以留空。例如，声明 64 个输出引脚的 VST2 乐器只需一路辅助返回，就能使用主输出和第 63、64 个引脚。尽管轨道只需一条发送，旧版工程仍会拒绝辅助输出 31。CLAP 则完全无法连接辅助总线。

工程把总线编号用作掩码位号。音频图和工作进程预留固定长度的数组，控件则根据格式推断可用端口。只放宽一处上限，其他检查仍会拦截。若改按工程中的最大编号分配空间，单条离线发送就可能决定实时缓冲区的大小。

## 分开处理编号、接线和存储空间

- [路由模块](../../protocol/src/routing.rs)分别将输入和输出方向的辅助总线正整数编号排序、去重。[音频图](../../engine/src/audio/graph.rs)在处理前将每条连接映射到紧凑排列的槽位。从总线 1 改接到总线 31，即使仍只占一个槽位，也需要新的工作进程。
- [IPC 19](../../engine/src/plugins/host/ipc.rs)校验所选编号、映射大小和[环形缓冲区步长](../../engine/src/plugins/host/shared/ring.rs)。输入和输出数量对调后，总字节数可能不变。任一方向的步长不符都要拒绝。读完所有输入后才能复用槽位写入输出。
- 原生存储仍须计入未接线的端口。[VST2](../../engine/src/plugins/host/vst2/pins.rs)为每个引脚保留独立缓冲区。[CLAP](../../engine/src/plugins/host/clap/buffers.rs)将枚举序号映射到单声道或立体声缓冲区。[VST3 ABI 8](../../engine/src/plugins/host/native/bus_plan.h)仅为接通的音频总线协商立体声，拒绝接通控制电压总线。各格式的原生预算和共享映射预算须分别核对。
- [选择器](../../ui/src/plugins/parts.rs)使用宿主报告的数量或匹配且扫描成功的 VST2 声明。布局未知时保留已有路由。示例中最后一对输出对应 OUT 32，与声部的 MIDI 通道编号无关。

## 静态核对与待验项

静查确认，只接辅助输出 31 时，它映射到辅助槽位 0，主通路另行传递。[路由用例](../../protocol/src/routing/vst2.rs)和[音频图用例](../../engine/src/audio/graph.rs)覆盖高编号和共用槽位。用 `stereo_bus_metadata_` 检查映射不匹配和预算超限，用 [`clap_ports_`](../../engine/src/plugins/host/clap/tests.rs) 检查端口声明和音符输入选择，用 [`velto_vst3_bus_plan_test`](../../engine/src/plugins/host/native/bus_plan_test.cpp) 检查协商与隔离，用 [`sparse_mixer_`](../../ui/src/panels/routing.rs) 检查端口选择和布局变化。

本次只阅读了检查代码。编译、回归运行、原生兼容性、交互接线、音频和导出仍待验证。

相关案例 · [VST2 布局被拒绝后处理器身份丢失](2efaac68-6c22-4f17-b527-6b6a7f52faff-vst2-layout-identity.zh.md) · [共享乐器返回与已有发送重复](2ec4b68c-4e20-4172-ab11-9e31fc4d0b6e-duplicate-instrument-return.zh.md)
