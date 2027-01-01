# 撤销到原值后，重开又出现已保留的修改

[English](2428f7f1-676b-43df-80ac-38b49f84942e-retained-draft-baseline.md) | 中文

## 症状与原因

保留增益修改后撤销到原值，未保存指示已熄灭。用同一凭据重开时，旧修改又出现了。引擎未能区分内存中的版本标记和磁盘上实际保留的副本。

## 修正

[草稿管理](../../engine/src/session/drafts.rs)单独记录保留副本是否存在。回到基准且没有私有资源时，移除当前身份的过期副本。移除失败则保留错误提示和未保存状态。[受保护的清单](../../engine/src/session/draft_store.rs)也记录原资源清单的摘要。基准资源变化时，恢复出的增量只能作为隔离副本使用。

## 验证与限制

`returning_to_the_base_does_not_resurrect_a_previously_kept_draft` 先复现旧修改回归，修正后通过。`retained_note_history_cannot_replace_a_different_resource_base_on_reopen` 模拟基准不符，也已通过。两项均使用临时存储，未验证正式账户保护。

## 跨保存保留撤销步骤

共享工作区的需求改变了清理规则。保存或撤销回已保存内容后，仍可能有可用的撤销和重做步骤。[日志](../../engine/src/session/drafts/journal.rs)分别记录当前内容、保存基准与保留的历史栈。未保存指示取决于当前内容与已保存状态的差异。即使将保留步数设为零，也仍能保留草稿。

其他参与者发布修改后，空白的只读视图还可能停留在旧的已保存版本。[视图刷新](../../engine/src/session/drafts.rs)仅在这个视图既无本地修改、也无保留步骤时自动跟进。它读取已发布版本，避免暴露未发布的编辑。
