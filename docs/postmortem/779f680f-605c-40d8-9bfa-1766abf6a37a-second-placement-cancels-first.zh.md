# 添加第二台设备取消了第一台的待开窗口

[English](779f680f-605c-40d8-9bfa-1766abf6a37a-second-placement-cancels-first.md) | 中文

## 症状与复现

在第一台设备的宿主就绪前连续添加两台设备。无条件检查修订号会在第二次本地编辑提交时丢掉第一项任务。

## 原因与修复

只有匹配本机放置操作且修订号恰好递增一次的回复才能让之前的启动请求继续执行。丢弃旧读请求标识，在下一份快照中重新核实文件、工程和完整设备身份。撤销、删除、断线和切换工程仍使请求失效。

## 验证与边界

`two_local_adds_each_start_and_open_once_across_a_revision_change` 模拟每台设备各启动、开窗一次，并忽略迟到回复。仅检查协议顺序，不能推断实际启动耗时。

核对位置 · [tests.rs](../../ui/src/plugin_launch/tests.rs) · `9903ead`

相关案例 · [首位插入乐器后运行中的效果器组被撤下](e88da53d-e49d-468f-b0ba-9fbc063484aa-effect-group-shift.zh.md) · [把编辑器忙误报成不支持原生界面](8425004e-ce1d-4944-ac5a-c48b7f375f2e-editor-busy-error.zh.md)
