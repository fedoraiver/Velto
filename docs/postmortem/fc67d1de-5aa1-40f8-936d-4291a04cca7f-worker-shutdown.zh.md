# 停止插件工作进程可能阻塞整个会话

[English](fc67d1de-5aa1-40f8-936d-4291a04cca7f-worker-shutdown.md) | 中文

## 触发条件与证据

在 Windows x64 的 `615610bf` 上，批量测试在每个会话内逐个加载 VST3，不播放音频，也不打开编辑器。Battery 4、FM8 FX、Guitar Rig 7、Kontakt 8、Master Match X、Spatial EQ 和 T-RackS 6 均通过准入。随后 CLI 发送 `stop` 时超时，报告 Windows 错误 10060。稍后都能成功移除设备。

在 Kontakt 8 的测试中，停止请求发出 187.7 秒后，MCP 状态请求仍然超时。到 200.5 秒时首次观测到请求成功，`hosts` 列表为空。这些观测只能界定恢复时间范围，无法判定具体阻塞在哪个系统调用，也无法证明七个插件内部存在相同的原因。

## 原因与修复

[会话命令](../../engine/src/session/plugin_host.rs)同步移除宿主组。短暂等待正常退出后，[工作进程析构逻辑](../../engine/src/plugins/host/ipc.rs)调用 `kill`，即使终止请求失败也会无限等待。进程迟迟不退出时，会话就可能无法响应无关请求。即使终止请求成功，仍需确认进程已退出。

先撤销映射，最多等待 30 毫秒接收在途回复，再给正常停止留出 150 毫秒，随后将子进程的原始句柄交给[共享回收器](../../engine/src/plugins/reaper.rs)。两个线程独立轮询，终止请求失败时重试，只有观测到退出后才通知完成。调用方最多等待这份回执 100 毫秒。同一回收器也处理废弃的[预热进程](../../engine/src/plugins/host/ipc/prewarm.rs)和 [Windows 句柄交接](../../engine/src/plugins/native_ipc.rs)失败的情况。

若未及时确认退出，`stop` 返回 `busy`。[宿主登记表](../../engine/src/plugins/host/mod.rs)在 `stopping` 中列出代次和所有受影响的实例，清理工程时也保留记录。等待期间禁止重复启动这些实例，并阻止[最后一个客户端离开后的引擎退出](../../engine/src/plugins/host/idle.rs)，其他组仍可使用。故障组保留原始原因和恢复点。另见[故障组如何保留错误](e9b11688-dee3-480d-b751-c4c21a8f241e-worker-failure-cause.zh.md)和[预热进程如何保留预留名额](f8ca4df1-5e41-4e98-b1e3-a37905559b10-worker-checkout.zh.md)。

## 验证与局限

两个以 `delayed_exit_` 开头的[无声 IPC 测试](../../engine/src/plugins/host/ipc/tests.rs)在卡住的测试进程退出后暂扣回执。它们检查停止等待上限、其他组的控制、过期代次、工程清理、空闲检查以及确认退出前后的重启条件。[受管关闭测试](../../engine/src/plugins/host/ipc/idle/tests.rs)覆盖异常退出。

源码核查确认存在无界等待。编译、无声测试和 Windows 实机复测仍待完成。复测七个案例时应同时轮询另一组，并核对停止成功的响应始终晚于进程退出。原故障未取得线程转储。
