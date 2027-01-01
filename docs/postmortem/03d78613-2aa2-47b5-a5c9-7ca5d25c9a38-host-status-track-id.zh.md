# 轨道 ID 导致宿主恢复测试误报

[English](03d78613-2aa2-47b5-a5c9-7ca5d25c9a38-host-status-track-id.md) | 中文

## 测试失败的原因

获准重启后，[恢复测试](../../engine/src/plugins/host/tests.rs)在序列化后的整段状态中搜索 `"keys":` 和 `initial`。[宿主状态](../../engine/src/plugins/host/mod.rs)开始按轨道报告负载后，测试工程的轨道 ID 成了 `track_load.keys` 这个属性。公开的实例信息中没有私有编辑器按键事件，测试仍然失败。

## 修正断言

保留名为 `keys` 的轨道，继续覆盖这个重名场景。检查重启后的实例是否报告编辑器已关闭，并确认 `keys` 和 `initial` 两个字段均不存在，即使值为 null 也不能出现。另将轨道的代次列表和映射字节数与新工作进程核对，这样还能发现重启后残留的旧负载数据。公开响应保持不变。

## 验证与局限

在 Windows x64 上，无论单独运行 `auxiliary_metadata_and_failed_delay_survive_denied_then_approved_restart` 还是与其他测试并行运行，都会触发同一个断言错误。在 `b18e3b20` 上仅修改测试代码后，该用例单独复测通过，涵盖恢复、空闲释放和并发计量读取的 7 项联合测试也全部通过。用例使用无声工作进程和合成状态，无法验证原生编辑器输入或厂商插件的状态恢复。

相关案例 · [固定总线映射导致插件无法按需接出高编号端口](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.zh.md)
