# 空闲释放可能中断排队中的实时导出

[English](a71ea88c-383e-463b-8db9-7e3d33f6cc2e-realtime-export-device-lifetime.md) | 中文

## 触发条件与根因

播放结束且没有现场音符或输入时，会话可能释放排队导出仍需使用的输出。空闲判断遗漏了等待设备时钟推进的任务。切到后台也可能中断导出。这与[等待最后一个现场音符和尾音结束](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.zh.md)的原因不同。

## 修正

[会话模式检查](../../engine/src/session/realtime.rs)把待处理的实时导出预约计入活动状态。还有预约时，拒绝切换到后台、进入休眠和启动录音。[队列](../../engine/src/exports.rs)一次只运行一个工作线程，在每项任务结束后释放其预约。即使前面还有别的文件，[失效预约](../../engine/src/exports/realtime.rs)也能及时释放。提交时必须已有活动输出，导出不会自行打开设备。

## 验证与边界

静态核对覆盖入队、取消、失效预约清理和空闲释放。在 macOS arm64 上，`realtime_export_requires_foreground_or_reserved_mode` 在不获取设备租约的情况下通过了四种模式的检查。`realtime_export_keeps_only_accepted_requests_live` 使用合成回复验证直接提交、重试和拒绝，检查通过。设备保活、回调时序和播放恢复仍需单独验证。
