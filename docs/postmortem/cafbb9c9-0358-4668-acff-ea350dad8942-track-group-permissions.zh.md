# 联动静音可能清除另一条轨道的独奏

[English](cafbb9c9-0358-4668-acff-ea350dad8942-track-group-permissions.md) | 中文

## 触发条件与原因

贡献者可以编辑轨道 A 并将其静音。若静音联动到 B，同一请求可能清除 B 的独奏。即便贡献者可编辑两条轨道，这一变化仍需要全工程权限。只检查 A 会漏掉 B。若源码中 `mute true` 遮蔽了 `solo true`，解除静音时会重写两行，只检查 B 当前生效的独奏状态也会漏判。

## 修复

[托管命令权限检查](../../engine/src/session/participants/access.rs)现在对每项编辑调用[轨道组权限检查](../../engine/src/edit/track_groups/mix.rs)。权限必须覆盖启用联动的所有目标，颜色和相对调整也包括在内。静音变化时检查源码声明的独奏状态。修改组定义仍需要全工程结构权限。[撤销时比较组定义](../../engine/src/session/participants/undo.rs)，忽略单纯的行号变化。另见[确认预览时的依赖检查](62eb8ce7-77ac-4f17-ab80-1c84e1ed49ee-track-group-merge-dependencies.zh.md)。

## 验证与范围

[托管命令分派测试](../../engine/src/session/participants/track_groups.rs)使用合成参与者和临时文件，均已通过。权限未覆盖某个成员时，直接编辑、事务、预览、合并预览和提案均被拒绝。文档、文件字节和两个历史栈保持不变。被遮蔽的独奏也需要全工程权限。收窄权限后，选择性撤销同样被拒绝。未验证登录和在线协作。
