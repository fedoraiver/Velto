# 撤销后重新导入或烘焙撞上保留源 ID

[English](3e883f19-865b-4ef6-9994-7a2ca0005ca6-curve-id-reuse-after-undo.md) | 中文

## 症状与复现

撤销导入后再次导入同一批控制数据。第一批源已从工程正文消失，却仍可从资源池复用。烘焙时也可能误用仍在保留的 ID。

## 原因与修复

只检查在用 ID 会让新对象占用保留身份。分配 ID 时也要检查保留的曲线源。即使客户端已提出候选名称，提交时仍须拒绝冲突。

## 验证与边界

`add_controls_chases_start_filters_channels_and_undo_restores_exact_text` 检查撤销前后均有三个保留 ID，再次导入后增至六个。另查 `chain_order_bypass_preset_copy_detach_and_bake_round_trip`。这些检查覆盖身份与文本历史，未测播放。

核对位置 · [resources.rs](../../engine/src/session/resources.rs) · `2395eed` · `eb04ab9`

相关案例 · [混合轨道误报 Missing pattern definition](a33e368d-0726-440a-9df8-01db2a017377-media-missing-pattern.zh.md) · [手动清理后撤销停在原地](3cf4e550-8f92-4767-a670-1eef33ffc34d-purge-stuck-undo.zh.md)
