# 首次播放响应漏报活动总线输出

[English](11122294-e509-4958-becb-66a85e22408c-first-physical-output-report.md) | 中文

## 现象与原因

已保存[总线物理输出分配](../physical-routing.zh.md)且输出尚未打开时，首次成功的 `play` 响应可能漏掉 `status.devices.active_bus_outputs`。之后轮询设备时才会看到预期的发送。直接读取已保存的分配又会把未启用的发送和其他工程的配置一起算进去。

[打开输出的逻辑](../../engine/src/session/realtime.rs)在[音频引擎](../../engine/src/audio.rs)准备并发布发送之前就复制了流报告。[播放控制更新逻辑](../../engine/src/audio/transport.rs)在成功后只复制了警告。[命令处理程序](../../engine/src/session.rs)随后把这份不完整的状态序列化到响应中。

## 修复与验证

计划成功发布后立即一起报告输出流、活动发送和警告。播放控制更新和[实时输出初始化](../../engine/src/session/midi_input.rs)都调用 `report_published_plan`。新计划没有发送时会清空之前的报告。[关闭设备](../../engine/src/session/devices.rs)时清空活动发送，保留已保存的选择。

[首包回归用例](../../engine/src/audio/devices/tests.rs)为两个工程配置发送，并在发布后的控制侧状态中只设置一路活动发送。用例先在设备轮询前检查序列化状态，再为下一份计划提供空列表。[双向失联回归用例](../../engine/src/session/devices.rs)检查两个错误是否都保留、活动路由是否清空，以及是否必须由有权限的客户端重新请求准备输入。

`physical_first_reply_reports_the_published_plan_without_a_device_poll` 和 `physical_duplex_loss_clears_active_routes_and_requires_authorized_rearm` 均在 macOS arm64 上通过。静查确认两条发布路径都在返回前更新报告。实际播放、驱动时序和硬件断开仍未验证。

生成响应快照时，引擎会单独检查[桌面端录音权限](5edb8127-c127-4145-ae89-df28cf225d9f-desktop-audio-permissions.zh.md)。
