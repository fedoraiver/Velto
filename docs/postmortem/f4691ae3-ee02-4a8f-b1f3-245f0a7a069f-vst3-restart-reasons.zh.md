# VST3 重启通知掩盖了实例失败的原因

[English](f4691ae3-ee02-4a8f-b1f3-245f0a7a069f-vst3-restart-reasons.md) | 中文

## 现象与原因

在编辑器中操作后，工作进程可能报告 `VST3 configuration changed or status failed. Restart the chain.`。在 `e3d53fb4` 中，[原生回调处理器](../../engine/src/plugins/host/native/bridge.cpp)用同一个失效标志表示标题通知、时序或布局变化、手势被拒、线程违规和队列已满。启动配置期间还会清除这个标志。[Rust 绑定](../../engine/src/plugins/host/native.rs)又将原生错误、异常和快捷键匹配数超限合并为同一条消息。仅凭该报告无法确定 Pianoverse 的实际触发原因。[编辑器打开缓慢](5d57643b-0145-4279-8e64-e39b873bccb8-slow-plugin-editor.zh.md)有独立的失败路径。

## 恢复边界

当时的 [ABI 7 桥接库](../../engine/src/plugins/host/native/bridge.h)按实例累积原始重启标志位并保留首个回调故障。轮询状态不会取走快捷键匹配结果。[控制线程的处理逻辑](../../engine/src/plugins/host/native/status.rs)按稳定参数 ID 刷新标题，保留启动值，并拒绝能力变化。请求重载、重新映射参数 ID 或报告未知标志时，需要显式决定如何恢复。

收到时序、I/O 或路由通知后，处理线程会在取下一包前停止处理。控制器所属线程在工作进程的同一把锁内复核以帧为单位的延迟和尾长、总线数量与声道布局。收到 I/O 请求时，它会按原有立体声总线和激活掩码重新协商，并比对已连接输入的路由目标。插件明确报告路由变化却无法核实目标时，复核失败。协商期间同步触发的通知最多再复核一次。结果不兼容时，实例保持失败状态，并报告阶段、原因、标志和安全处理建议。桥接库不会自动重启工作进程。

## 验证与限制

修复前能在源码中找到原有通用消息，修复后已移除。定向 Rust 格式、空白、PowerShell 语法检查，以及 API 顺序、布局声明和必需导出的静态比对均通过。独立内存模型覆盖了十二个已知标志位的全部 4,096 种组合、故障保留、实例隔离、新实例重试和重复通知。

[元数据回归](../../engine/src/plugins/host/native/status_tests.rs)可用 `vst3_status_` 筛选。[PE 测试](../../engine/src/plugins/host/bridge.rs)与[打包模拟](../../tools/test_velto_bridge.ps1)会拒绝 ABI 6。集成后，8 项假桥接用例、PE 检查和 PowerShell 5.1 与 7 的打包模拟通过。Windows 工作区及隔离目录内的 x64 Release 桥接库均编译通过，静态读取 PE 确认具备全部四个必需导出。

`scoped_status_` 无声用例验证了[按实例和代次返回故障](../../engine/src/plugins/host/ipc/tests.rs)、可选的初始状态探测、已有状态必须回读、标题刷新及[双语界面隔离](../../ui/src/plugin_launch/tests.rs)。启动时无法提供可选状态的设备仍须通过第一次状态检查。未运行真实工作进程与插件的交互、设备、音频或导出。Pianoverse 当时的变更标志仍然未知。
