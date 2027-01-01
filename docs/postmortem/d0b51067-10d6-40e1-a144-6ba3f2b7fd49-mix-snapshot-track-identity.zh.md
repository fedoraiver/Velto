# 替换后的轨道可能继承旧混音

[English](d0b51067-10d6-40e1-a144-6ba3f2b7fd49-mix-snapshot-track-identity.md) | 中文

## 触发条件与根因

为两条轨道保存[混音快照](../mix-snapshots.zh.md)，删除第二条，再复制第一条。[轨道 ID 分配逻辑](../../engine/src/edit.rs)可能复用已删除轨道的 ID。如果只核对这个 ID，旧混音就会套用到副本上。如果把已纳入快照的轨道文本整块复制，还会产生重复的 `mix_uid`，导致工程无效。

集成时发现了这一风险。另一个独立问题[重建轨道继承了旧授权](28109ca9-ff95-45dd-8a18-e7edbebc588f-recreated-track-grant.zh.md)涉及新轨道的访问权限。即使授权和轨道列表发生变化，用户仍需能查看旧混音。

## 修正

[保存快照](../../engine/src/edit/mix_snapshots.rs)时，保留现有轨道和所有快照记录占用的 UID，包括已缺失轨道的 UID。按工程中的轨道顺序分配新 UID，让同一份源文本上的预览和提交结果一致。复制轨道时清除 UID。[删除没有其他用户编辑的网络内部节点](../../engine/src/edit/network/write.rs)时，允许移除身份行，同时保留对用户控件的保护。

[对比逻辑](../../protocol/src/mix_snapshots.rs)同时核对每条轨道的 ID 和 UID。切换混音前先验证所有记录，再更改控件。任何一条身份不符都会阻止整批编辑，用户仍可查看或删除快照。[解析器](../../engine/src/format/mix_snapshots.rs)拒绝现有轨道之间重复的 UID，同时允许快照保留失效引用。

## 验证与边界

在 Apple 芯片的 Mac 上，[引擎测试](../../engine/src/session/mix_snapshots/tests.rs)使用合成文本和临时存储，均已通过。`removed_or_recreated_track_blocks_the_entire_recall` 覆盖轨道缺失、副本复用原 ID、副本首次纳入新快照三种情况。每次拒绝切换后，源文本、版本号、撤销深度和磁盘内容都保持不变。`preview_switch_and_undo_preserve_unselected_tracks_and_automation` 检查预览与提交一致、重排、改名、一次撤销以及无变化请求后仍可重做。未使用实时音频、已安装的插件或用户工程。

另见[快照身份与历史权限](aade1e97-7b82-44f2-aeea-980f99535e77-mix-snapshot-history-scope.zh.md)。
