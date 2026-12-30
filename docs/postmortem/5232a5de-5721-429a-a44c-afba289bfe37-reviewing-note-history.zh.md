# 音符修改送审时被私有资源检查拦截

[English](5232a5de-5721-429a-a44c-afba289bfe37-reviewing-note-history.md) | 中文

## 症状与原因

贡献者在获准轨道上只改了一个音符的力度。正常编辑会保留音型的旧版本，原检查将所有变更的资源文件都当成私有附件，导致送审失败。

## 修正

[资源池](../../engine/src/resource_pool/draft.rs)辨认音型和曲线的版本历史，同时核对保护状态、录音标识和无关成员未变。[提案](../../engine/src/session/draft_proposals.rs)固定文本差异。批准时根据已发布的工程和获准文本重建所需版本，私有文件不进入提案。

## 验证与限制

`a_contributor_can_submit_a_note_without_sharing_private_resource_history` 修正前失败，修正后通过。它检查了批准前的共享音符，并解包核对发布结果。`approving_a_snapshot_preserves_edits_made_after_submission` 也已通过。两项均未加载插件。
