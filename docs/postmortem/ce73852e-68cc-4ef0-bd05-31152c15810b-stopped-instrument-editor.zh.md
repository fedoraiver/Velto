# 停播时原生乐器界面的试听可能得不到处理

[English](ce73852e-68cc-4ef0-bd05-31152c15810b-stopped-instrument-editor.md) | 中文

## 触发条件与证据

用户通过 Velto 键盘能听到 Ample Ethno U，但点击乐器自己的琴键或琴弦时没有声音。内嵌视图显示了弦号和品位提示，这只能证明悬停有反馈。按下后是否启动内部发声由插件决定。

停播时，如果没有实时发声、监听和剩余尾音，[Playback::mix](../../engine/src/audio.rs) 会跳过处理图。[工作进程](../../engine/src/plugins/host/ipc.rs) 仍能分发窗口消息，但处理器只消费宿主提交的片段。插件内部试听未必产生 Velto 输入事件。[前台会话](../../engine/src/session/realtime.rs) 也可能已经释放输出。由此可以确认宿主调度有缺口，具体插件如何处理点击、选择哪个输出仍待确认。

## 唤醒现有路由

[工作进程的鼠标观察器](../../engine/src/plugins/host/worker/mouse.rs) 只观察自己的界面线程。两种窗口模式都保留[经核验的原生窗口](../../engine/src/plugins/host/worker/placement.rs)及其子窗口。在乐器任一可见控件上按下鼠标左键都可以请求处理。仅打开、聚焦或悬停不会触发请求。私有 IPC 从第 13 版开始按工作进程代次传递[合并后的活动标记](../../engine/src/plugins/host/worker/pointer.rs)，不传递坐标、窗口句柄或虚构的 MIDI 事件。

[宿主](../../engine/src/plugins/host/mod.rs)要求乐器界面已经获批并打开，且插件链健康、仍与当前工程匹配。[会话](../../engine/src/session/plugin_editor.rs)检查播放状态和设备使用资格。只有新的鼠标按下事件才能申请输出。按住鼠标且编辑器保持鼠标捕获时，每 250 毫秒最多续期一次，最多持续 30 秒。失去捕获或关闭界面会停止续期。采样率不匹配时准备失败，乐器仍保留运行状态。

[回调的处理帧数](../../engine/src/audio/drain.rs) 包括路径延迟，再加上两秒与宿主已有尾音时限中的较长者。后续请求可以延长处理时间，时长不会逐次累加。空闲输出释放前，回调须在当前计划中确认请求。[停播时钟](../../engine/src/audio/graph/hosted.rs) 保持工程时间不动。[处理图](../../engine/src/audio/graph/schedule.rs) 沿用已启用的主输出和辅助输出路由、静音、独奏和主输出处理。另见[实时音符结束前前台输出就已关闭](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.zh.md)。

## 验证与限制

隔离的 Rust 元数据测试覆盖了鼠标活动、处理帧数和回调报告中的快速点击、保持捕获、松开、失去捕获、超时、路径延迟、尾音重叠和空闲释放。Windows 观察器通过了仅生成元数据的类型检查。[宿主测试](../../engine/src/plugins/host/tests.rs)中的 `editor_preview_requires_an_approved_current_instrument` 和[时钟测试](../../engine/src/audio/graph/hosted.rs)中的 `editor_preview_holds_the_project_clock_across_delayed_stages` 已在工作区联编后通过。

未测试真实窗口消息、设备、插件、处理块或音频输出。若厂商窗口使用其他线程或通过这条鼠标路径之外的方式处理输入，可能仍需单独调查。仅凭宿主键盘有声，无法确认插件支持内部试听，也无法排除它使用其他输出总线的可能。

## 纹理视图中的乐器按下事件

[转发给子窗口的消息](../../engine/src/plugins/host/worker/relay.rs)不会经过原生鼠标钩子。两种输入来源共用按住标记时，一方取消可能结束另一方的活动。[工作进程观察器](../../engine/src/plugins/host/worker/mouse.rs)现在分别跟踪原生按下和转发按下。只有当前乐器窗口才能发出有时限的活动信号。取消拖动时释放转发的按住状态。

[派发测试](../../engine/src/plugins/host/worker/input_policy/tests.rs)使用模拟子窗口和[指针计时逻辑](../../engine/src/plugins/host/worker/pointer.rs)，检查信号及其持续时间。实际发声表现仍未验证。
