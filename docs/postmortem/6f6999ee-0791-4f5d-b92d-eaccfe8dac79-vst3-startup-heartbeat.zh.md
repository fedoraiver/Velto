# Windows 消息回调耗时过长可导致 VST3 准入后心跳超时

[English](6f6999ee-0791-4f5d-b92d-eaccfe8dac79-vst3-startup-heartbeat.md) | 中文

## 触发条件与证据

在 Windows x64 上启动 Arturia Analog Lab V VST3，不打开编辑器，也不开始播放。使用引擎 `615610bf` 和桥接库 `871a1175` 时，五次测试中有三次通过了第十秒的检查，两次在准入后报告 `Plugin control timeout or invalid response`。在 `hosts` 中看到该代次只能确认已通过准入，无法确认之后的心跳是否收到回复。

另一组五轮跟踪显示，[工作进程的所有者线程](../../engine/src/plugins/host/worker/rack.rs)开始处理消息约半秒后，进入耗时较长的 [Windows 消息回调](../../engine/src/plugins/host/native/editor.cpp)。第三、四轮各有一次消息分发分别持续了 2,047 毫秒和 2,000 毫秒，采样时仍未返回。第一轮的同一批消息处理跨越了多个回调。跟踪中未见访问冲突。采样只能确定回调已耗费的时间下限。

## 心跳为何超时

即使没有可见的编辑器，工作进程仍会处理消息。读取线程可以将 `Idle` 请求放入队列，但所有者线程必须等当前消息分发返回后才能处理请求。限制每批消息的处理时间无法中断单个回调。原先的[控制轮询](../../engine/src/plugins/host/ipc.rs)在两秒期限到达且回复队列仍为空时撤下整组。仅凭这条诊断无法区分进程崩溃、帧格式错误和回调阻塞。另见[原生输出破坏控制帧](822b5d7a-301c-4afd-8209-0988a578bf50-native-stdio.zh.md)。

## 仅在启动期间给予有限宽限

只有 Windows 上完全由 VST3 设备组成的在线宿主组[通过准入](../../engine/src/plugins/host/recovery.rs)时才开始计时。对于准入后未满三秒时发出的周期性心跳，非阻塞轮询只在距同一次准入未满八秒时接受通过校验的回复。后续回复不会推迟截止时间，超时也不会重发。准入满三秒后发出的心跳沿用普通的两秒期限。

首次[音频交换](../../engine/src/plugins/host/shared.rs)、显式编辑器请求、同步控制或[受管关停](../../engine/src/plugins/host/ipc/idle.rs)都会结束宽限。同步等待在途回复时沿用请求的原始期限。离线工作进程和 ARA 工作进程不会进入这条路径。在等待受保护的心跳回复期间，轮询仍会检查进程是否退出。管道故障处理、令牌校验、处理器故障检测和[独立的关停时限](fc67d1de-5aa1-40f8-936d-4291a04cca7f-worker-shutdown.zh.md)继续生效。

## 验证与局限

在 Windows x64 上按原有构建流程验证 `eadceb68`，`test --no-run` 编译成功。选取的 99 项测试全部通过（引擎 42 项，GUI 57 项）。七项 [Windows 心跳测试](../../engine/src/plugins/host/ipc/tests/startup.rs)中有六项通过。它们在本地暂扣测试进程的回复，检查时间边界、多次心跳、过期回复、显式控制、关停、管道关闭、处理器故障和进程提前退出。`startup_heartbeat_is_limited_to_live_vst3_before_audio_or_editor_work` 会调用 `endpoint.exchange`，而此次验证不涉及音频交换，因此仅列出该测试，未执行。

在 macOS 上验证 `eadceb68`，工作区构建及引擎、GUI 两个二进制目标的 `test --no-run` 均成功。选取的 29 项共享代码测试全部通过。七项 Windows 专属测试均未列入 macOS 测试清单。

在 Windows x64 上按原有构建流程验证 `90949271`，工作区构建成功。五次实机启动 Analog Lab V VST3 均未打开编辑器。每轮最后一次检查在准入后 10.12 至 10.20 秒之间，工作进程均仍在运行。一次停止请求直接确认退出，另外四次先提示 `Waiting for the plugin worker to exit`。五次均成功移除设备。最终通过 MCP 核对宿主状态和设备列表，未发现残留的工作进程或测试设备。

测试未人为延长回调。五次实测无法确定是否有心跳实际用到了额外时限。原始跟踪也无法确定两次耗时较长的回调原本何时会返回。
