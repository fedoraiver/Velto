# 多选切换可能抵消一次联动编辑

[English](a410d88b-4316-456d-9cfd-f72d17c0d155-track-group-switch-batches.md) | 中文

## 触发条件与原因

选中两条静音状态相反且静音已联动的轨道，然后切换静音。若对每条选中轨道分别取反，会生成相互矛盾的写入，最后一个请求可能抵消第一个请求。连续清除开关的批量处理又只考虑了指名的轨道，可能留下仍然打开的联动开关。

## 修复

[多选操作](../../engine/src/automation/common_edits.rs)对每个启用了相应开关联动的组，采用工程顺序中第一个选中成员的目标值。已暂停或未联动的控件仍独立切换。[开关编辑](../../engine/src/edit/track_groups/mix.rs)按请求值联动，即使第一条轨道已经是目标值。批量清除分别收集静音和独奏目标。显式事务仍按顺序执行，后续请求可以有意修改前一步的值。

## 验证与范围

[多选和事务测试](../../engine/src/edit/track_groups/tests/transactions.rs)已通过，覆盖反向选择顺序、混合状态、暂停联动、显式覆盖和单步撤销。[开关测试](../../engine/src/edit/track_groups/tests.rs)逐一比较各联动组合下重复清除与单次直接请求的结果。测试使用合成文档，未验证实体控制器。另见[隐式修改独奏需要的权限](cafbb9c9-0358-4668-acff-ea350dad8942-track-group-permissions.zh.md)。
