# 轨道联动可能在同一次编辑中覆盖宏目标

[English](c09da870-6d8e-4e3b-8a81-f31d61968af8-linked-macro-targets.md) | 中文

## 触发条件与原因

两条增益联动的轨道起始值分别为 −12 和 0 dB。把两者绑定到相同范围，并请求设为 −18 dB。第一次调整后，两者分别为 −18 和 −6 dB。再把第二条轨道设为 −18 dB，第一条就变成了 −30 dB。两次[相对调整](../../engine/src/edit/track_groups/mix.rs)都合法，但同一个宏位置要求两个映射值同时成立。单独检查各自的范围无法发现冲突。

## 修复

[宏事务](../../engine/src/session/parameter_macros.rs)按顺序暂存工程编辑，在暂存插件写入前，按轨道实际精度比较最终混音值和请求值。后续调整或开关联动导致某个目标偏离请求时，拒绝整次编辑。只绑定一个成员就能保持组内的相对电平。普通有序事务的行为保持不变。

[托管权限检查](../../engine/src/session/participants/access.rs)按基值写入操作逐一解析映射值，覆盖联动成员和[隐式独奏变化](cafbb9c9-0358-4668-acff-ea350dad8942-track-group-permissions.zh.md)。反向映射的静音开关可能在宏位置较低时开启。

## 验证与边界

[联动目标测试](../../engine/src/session/parameter_macros/tests.rs)检查冲突时工程文本、历史和内存适配器是否保持不变。解除第二条轨道的绑定后，可以一次提交、一次撤销。[权限范围测试](../../engine/src/session/participants/tests.rs)覆盖只拥有部分成员权限和拥有全部成员权限时的直接写入、预览和事务。

两项检查均使用合成工程，在 macOS arm64 上通过。本轮未验证在线协作、播放和 Windows 客户端。
