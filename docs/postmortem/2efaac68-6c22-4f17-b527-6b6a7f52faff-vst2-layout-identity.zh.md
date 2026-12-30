# VST2 布局被拒绝后处理器身份丢失

[English](2efaac68-6c22-4f17-b527-6b6a7f52faff-vst2-layout-identity.md) | 中文

## 证据与原因

报告的 31 个失败项中，22 个 VST2 模块未通过旧版的声道布局检查，另有 5 个模块因声明为带音频输入的乐器而被拒绝。[VST2 探测代码](../../engine/src/plugins/host/vst2/mod.rs)已读出身份信息，但只有通过宿主的角色检查才会返回这些信息。缓存只留下了错误。延长重试时限无法改变宿主的布局限制。

`MUtility.dll` 的旧记录无法确定具体是哪一项声道数或配对限制导致了拒绝。`Ample Ethno U.dll` 的记录表明它是带音频输入的乐器。两份报告都没有给出实际输入和输出声道数。反馈中的 VST3 版本仅有扫描成功的记录，启动和发声情况仍未验证。

## 原修复

探测代码开始在检查宿主资格前上报已校验的身份和带符号的输入、输出声道数。当时的[布局检查](../../engine/src/plugins/diagnostics.rs)允许零个或两个输入声道，以及一至十六组立体声输出。乐器必须能接收 MIDI，且不得有音频输入。宿主在恢复状态后再次核对实际配置。

[插件目录和缓存](../../engine/src/plugins/mod.rs)同时保留失败信息与供展示的身份。失败的类不能挤掉可用的同 ID 副本。[新增设备](../../engine/src/session/plugin_history/devices.rs)时会拒绝绑定到已知布局不兼容的 VST2 文件，[宿主查找](../../engine/src/plugins/host/mod.rs)也会排除包含错误的模块。现有实例、撤销和未绑定文件指纹的占位设备仍可使用。旧记录丢失的身份和声道数只能通过重新授权扫描获得。

## 原修复的验证结果

[元数据测试](../../engine/src/plugins/tests/scan_reports.rs)覆盖了非法声道数、立体声边界、带输入的乐器、缓存恢复、重复项优先级和被拒绝的工程编辑。[宿主查找测试](../../engine/src/plugins/host/tests.rs)检查了带错误的身份无法用于解析已绑定的设备。定向格式和空白检查通过。联编后的扫描报告与宿主查找测试在原有限制下通过。未使用原生插件或音频设备。

## VST2 布局支持范围的需求变更

[当前宿主](../plugin-host.zh.md)支持单声道、奇数声道、侧链和带音频输入的乐器。需要分别核对原始声明、已启用的路由和上次扫描结果。

- **声明和角色。** [`DeclaredIo::vst2_buses`](../../protocol/src/plugins.rs) 接受 0 至 8 个输入声道和 1 至 32 个输出声道，分别除以二后向上取整，任一数量越界就返回 `None`。`layout_error` 只检查数量。[原生宿主](../../engine/src/plugins/host/vst2/mod.rs)另行检查角色、MIDI 能力、替换处理回调和参数访问能力。明确拒绝接收 MIDI 的乐器无法通过检查。若答复为未知，插件必须带有合成器标志、归入合成器类别或主动请求 MIDI。乐器仍须占据首个插入位。只有带音频输入的乐器才能在此接收媒体和路由送来的音频。
- **路由和恢复。** [VST2 处理代码](../../engine/src/plugins/host/vst2/process.rs)按顺序将声道两两配对，单声道输入取左右均值，单声道输出复制到左右两侧，未连接的输入置零。[音频图](../../engine/src/audio/graph/hosted.rs)将音符与首个插入位的音频输入对齐。七个和八个输入声道都占用四条总线，因此 [IPC 14](../../engine/src/plugins/host/ipc.rs) 除了总线数 `audio_inputs` 和 `audio_outputs`，还传递准确的 `declared_io`。即使总线数相同，只要声道数或乐器角色改变，状态更新或[重启](../../engine/src/plugins/host/recovery.rs)就会失败。
- **缓存中的失败记录。** 两条旧错误只能说明曾经被拒绝。记录缺少声明时，应保留未知状态。[重新验证](../../ui/src/plugins/scan.rs)会按模块 ID 和指纹显式请求扫描。读取缓存不会运行模块或清除错误。只有宿主预检通过后才会[建议关联格式](../../ui/src/plugins/placement/products.rs)，原先选择的设备保持不变。

## 扩展后的验证范围

已静态核对声道映射、角色检查、工作进程状态、路由和重新验证流程。联编后，以下检查使用模拟声明、路由图和目录条目，均已通过。

- 用 `vst2::layout::tests` 检查非法数量、缺失回调、拒绝 MIDI 和未配对的声道。通过[回调测试](../../engine/src/plugins/host/vst2/callback.rs)检查未连接的引脚，通过 [IPC 测试](../../engine/src/plugins/host/ipc/tests.rs)检查缺失的声道声明和不可用的总线。检查[故障恢复](../../engine/src/plugins/host/tests.rs)能否拒绝角色变化或总线数相同但原始声明不同的实例。
- 通过[宿主计划](../../engine/src/plugins/host/plan.rs)检查首个插入位限制、媒体输入和静音降级。通过[路由](../../protocol/src/routing.rs)检查非连续连接、非法总线编号和环路。
- 检查显式扫描成功前[缓存中的拒绝记录](../../ui/src/plugins/scan/tests.rs)是否仍会阻止使用，并检查宿主可用性未知时是否隐藏[格式建议](../../ui/src/plugins/placement/products/tests.rs)。

本次未执行新的扫描、原生启动、音频处理或导出。两个 DLL 的实际声道声明和兼容性仍然未知。

另见[扫描超时后缺少阶段信息](4a4aa743-7c35-410b-953a-637a0525d361-native-scan-deadlines.zh.md)。

## 扩大 VST2 布局范围

反馈中的 bx_glue 声明为 16 入 8 出，UVI Player 声明为 0 入 34 出，分别超过旧版 8 入和 32 出的声道上限。新需求覆盖 0–16 个输入引脚和 1–34 个输出引脚。最后一对输出对应辅助总线 16 或声部输出 17。互不重复的 MIDI 通道仍然最多 16 个。

[路由规则](../../protocol/src/routing.rs)和[发送编辑命令](../../engine/src/edit/routing.rs)共用输入编号解析。原先后者单独限定了三个后缀。[工作进程](../../engine/src/plugins/host/vst2/process.rs)预分配独立缓冲区，未连接的输入清零。[私有 IPC 17](../../engine/src/plugins/host/shared.rs)传递七路侧链和十六路辅助返回。最后一路返回放在原有 VST3 ABI 7 数据块之后。VST3 和 CLAP 仍各自遵循独立限制。[旧拒绝记录](../../engine/src/plugins/diagnostics.rs)保留处理器身份和错误，直至用户主动请求[重新验证](../../ui/src/plugins/scan.rs)。

新测试在旧代码上发现第 33 个输出引脚和辅助输出 16 被拒绝。修改协议后，命令测试又发现了单独限制侧链后缀的问题。联验通过 4 项协议、31 项引擎和 63 项桌面检查，其中包括静音和独奏的独立回归。[模拟声明](../../engine/src/plugins/host/vst2/layout.rs)、[IPC 元数据](../../engine/src/plugins/host/ipc/tests.rs)、[路由编辑](../../engine/src/edit/routing_tests.rs)及[设置页输入模拟](../../ui/src/plugins/scan/tests.rs)覆盖两组反馈布局、无效及奇数声道、稀疏掩码、撤销及显式重试。未测试真实插件、扫描、音频处理、设备或渲染。两款已安装产品的实际表现仍需单独验证。
