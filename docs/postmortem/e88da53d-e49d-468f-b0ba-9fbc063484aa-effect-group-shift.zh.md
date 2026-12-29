# 首位插入乐器后运行中的效果器组被撤下

[English](e88da53d-e49d-468f-b0ba-9fbc063484aa-effect-group-shift.md) | 中文

## 症状与复现

在运行中的效果器链前插入乐器，所有效果器下标都后移一位。此后只启动新乐器会使原效果器失效。

## 原因与修复

按位置严格比较把整体偏移误判为替换。仅在运行态协调时，先核对已就绪效果器整组的原轨道、连续槽位、模块路径、类、指纹、状态和顺序，再统一更新位置。重新执行总线与计划校验。其他身份检查保持严格。

## 验证与边界

三个 `shifted_effects_` 元数据用例覆盖插入与撤销、局部变化和总线改接。不兼容时整组拒绝，不能只移动一部分。未测真实处理器连续性。

核对位置 · [mod.rs](../../engine/src/plugins/host/mod.rs) · `19d1817`

相关案例 · [共享乐器返回与已有发送重复](2ec4b68c-4e20-4172-ab11-9e31fc4d0b6e-duplicate-instrument-return.zh.md) · [检查器把乐器加在效果器后面导致启动失败](04313295-06a1-4d47-9f4c-187444ff427a-inspector-instrument-position.zh.md) · [添加第二台设备取消了第一台的待开窗口](779f680f-605c-40d8-9bfa-1766abf6a37a-second-placement-cancels-first.zh.md)
