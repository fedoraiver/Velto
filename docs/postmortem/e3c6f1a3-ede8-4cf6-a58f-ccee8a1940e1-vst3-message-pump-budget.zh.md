# 连续派发 Windows 消息延误了 VST3 控制应答

[English](e3c6f1a3-ede8-4cf6-a58f-ccee8a1940e1-vst3-message-pump-budget.md) | 中文

## 触发条件与证据

[修复启动验证实例的生命周期](a8d82528-6796-4412-b78b-889e1c79e286-vst3-verifier-lifetime.zh.md)后，Analog Lab V 在未打开编辑器的情况下加载成功，随后仍有可能报出 `Plugin control timeout or invalid response`。[工作进程](../../engine/src/plugins/host/ipc.rs)先在控制线程上派发 Windows 消息，再取下一条管道请求。这次引擎在两秒期限届满时仍未从队列中取到应答。单凭该错误无法判断工作进程是否崩溃。

在 `repeat1Z` 跟踪记录中，第 77 轮消息泵在首轮开始 515 毫秒后启动。第 27 次派发约耗时 1,344 毫秒。紧接着，第 28 次派发在同一轮内又持续了至少 781 毫秒。期间控制线程没有返回处理服务调用。[消息循环](../../engine/src/plugins/host/native/editor.cpp)原本将每轮限制在 256 条消息以内，但两次回调就占用了控制线程两秒多。

## 在移除下一条消息前交还控制权

Windows 桥接层每轮用 `std::chrono::steady_clock` 计时，预算为 4 毫秒。没有待处理手势时，始终允许尝试取第一条消息。之后每次用带有 `PM_REMOVE` 的 `PeekMessageW` 取消息前都会检查实际经过的时间，快捷键被消费后也一样。预算耗尽时，工作进程可以返回处理控制管道，下一条消息留在 Windows 队列的原位置。手势暂停、快捷键规则、消息数量上限和控制请求时限均保持不变。

## 验证与限制

在包含 `6c9c59c7` 的正式桥接库上，原有四项 Windows x64 Release CMake 测试均以代码 0 退出。加入 `cf5937e9` 后，包括新增 [CMake 目标](../../engine/src/plugins/host/native/CMakeLists.txt) `velto_editor_pump_test` 在内的五项测试均以代码 0 退出。

[Windows 回归测试](../../engine/src/plugins/host/native/editor_pump_test.cpp)向仅接收消息的窗口投递消息并调用正式桥接库的 `Api::pump`。前两次回调各休眠 12 毫秒，必须分轮执行，每次返回后下一条消息仍须在队列中。其余 257 条消息必须按顺序各收到一次，每轮至多 256 条。机器繁忙时每轮可以少处理一些。

在 Windows 上使用 Rust 宿主 `edb42715` 和桥接库 `6c9c59c7` 实测 Analog Lab V VST3，五轮（`normal1Z` 至 `normal5Z`）均在未打开编辑器的情况下成功加载。每轮的 `generation` 均不同，末次检查均通过，时间在 10.06 至 10.11 秒之间。五轮均成功停止并移除。结果仅覆盖实测时的机器负载。

时间预算不能打断单次回调。在 `repeat3Z` 和 `repeat4Z` 中，单次派发分别持续了 2,047 毫秒和 2,000 毫秒仍未返回。这两种情况仍可能超过控制请求时限。创建视图时的延迟另见[原生编辑器打开较慢导致正常的插件宿主退出](5d57643b-0145-4279-8e64-e39b873bccb8-slow-plugin-editor.zh.md)。
