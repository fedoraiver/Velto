# 只有辅助音频输入的 VST3 乐器无法加载

[English](93ddf5a2-8148-4d9b-8e02-16bf8978623f-vst3-auxiliary-only-inputs.md) | 中文

## 发起协商前就已失败

在 Windows 上使用 `a1cf89c4`，不连接任何辅助总线直接启动 Surge XT 时，出现了 `VST3 stereo bus negotiation (check input and output indices and layouts) failed`。启动日志显示，插件有 1 条音频输入、3 条音频输出、1 条事件输入，没有事件输出。0 号音频输入是双声道的 `kAux` 总线，没有控制电压标志。`getBusArrangement` 成功返回了立体声掩码 `0x3`。

[总线方案](../../engine/src/plugins/host/native/bus_plan.h)假定每个方向的第一条总线都是主总线。它为轨道音频预留了 0 号输入，读到辅助总线声明后就返回了错误码 6，尚未调用 `setBusArrangements`。这条日志无法证明处理器拒绝了协商请求。

## 区分 SDK 布局和轨道路由

若设备有事件输入且音频输入全是辅助总线，按 SDK 顺序保留所有音频输入，维持各自声明的布局并分配独立的静音缓冲区。保持这些输入停用，拒绝显式侧链请求。[桥接库](../../engine/src/plugins/host/native/bridge.cpp)将 `audio_inputs` 报告为 0，将 `instrument` 报告为 true，符合[工作进程的状态检查](../../engine/src/plugins/host/native/status.rs)和[乐器轨道规则](../../engine/src/plugins/host/plan.rs)。主输出和已连接的总线仍须支持立体声。若辅助输入之后还有主输入，则拒绝该布局。复核时要检查包括停用总线在内的所有声明。

关于 SDK 索引和数据包槽位的区别，见[固定总线映射导致插件无法按需接出高编号端口](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.zh.md)。

## 验证和限制

源码核对确认，原日志中的声明会触发主总线检查，新方案对这种布局会跳过轨道输入复制。独立的[总线方案测试](../../engine/src/plugins/host/native/bus_plan_test.cpp)新增了 `instrumentWithAuxiliaryInputsOnly`，检查报告的输入总线数、启用状态、静音和额外的单声道辅助输入，并确认缺少事件输入、缺少主输出、显式请求侧链或总线角色改变时会拒绝该配置。

使用原桥接库时，Analog Lab V 也在 0 号输入处失败。它和 Surge XT 一样，有一条立体声辅助输入和一条事件输入，但只声明了一条音频输出。在 Windows x64 上以 Release 配置构建 `8560eec6` 的桥接库成功，`velto_vst3_bus_plan_test` 以退出码 0 结束，两款 VST3 乐器均按默认路由成功加载。Analog Lab V 的编辑器成功打开。Surge XT 的编辑器在挂接后调整隐藏窗口尺寸时失败，属于独立问题。音频播放仍待验证。
