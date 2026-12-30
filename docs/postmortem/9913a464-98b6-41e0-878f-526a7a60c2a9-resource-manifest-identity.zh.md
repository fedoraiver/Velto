# 写入工程 ID 后，草稿恢复与工程包保存同时受阻

[English](9913a464-98b6-41e0-878f-526a7a60c2a9-resource-manifest-identity.md) | 中文

## 触发条件与症状

原工程包的版本行是 `velto 1`，没有持久工程 ID，资源池中已有保留版本。调用 `persist_project_id` 后，工作文本发生变化，随后的草稿校验报出 `A retained draft member was changed or removed.`。撤销后，版本行恢复原样，但 `.velto-resources/` 下留下了两份 `pool-*.json`。[目录校验](../../engine/src/package_workspace/storage.rs)又针对多出的清单报出 `Uncommitted or changed workspace entry`。

自动更新恢复数据、`keep_draft` 和 `save_package` 都要读取同一组[草稿成员](../../engine/src/package_workspace/draft.rs)。[恢复日志](../../engine/src/session/drafts/journal.rs)报出“Workspace recovery could not be updated”，同时发布也失败了。窗口仍可显示的修改，可能既没写入工程包，也没进入最新的恢复记录。请保持会话打开，保留文件以便诊断。不要为通过校验而删除清单，也不能假定这些修改可以恢复。

## 为什么撤销没有修复工作区

[资源清单](../../engine/src/resource_pool/manifest.rs)的文件名和归属在 ID 固定前由 `file:project.velto` 决定，固定后由 `project:<id>` 决定。[工程包成员清单](../../engine/src/package/inventory.rs)根据当前版本行选择资源清单。草稿校验既要求选中的成员包含所有基线路径，又要求磁盘目录与所选成员完全一致。

写入 ID 后，即使归属于文件的清单仍在磁盘上，它也不再入选。撤销后，这份清单重新入选，但归属于工程的清单又落在了所选成员之外。仅还原版本行无法同时满足两项检查。

## 修正

[工作区](../../engine/src/package_workspace/draft.rs)将原工程包与本次打开时分配的 ID 绑定。在 ID 修改尚未发布时，工作区分别核对磁盘上的文件和应写入草稿或工程包的成员。只有归属于该文件和本次打开所用 ID 的两份清单可以共存，且格式和条目必须一致。引擎检查保留版本、保护标记、录音元数据和引用的数据块，拒绝无关归属、历史冲突和损坏的成员。

即使只有版本行变化，[发布过程](../../engine/src/package_workspace/draft/publish.rs)也会把资源池转到已保存的工程 ID 下。发布的工程包中只保留选中的资源清单。若写入失败，回滚时会先核对本次写入的文件，再恢复先前内容。其他写入者并发替换的文件必须保留。若旧工作区无法采用已保存的 ID，仍可读取它以便诊断，但在迁移成功前，发布和恢复日志更新都会受阻。

## 需求变化

现在[保存原工程包](../project-packages.zh.md)会自动固定本次打开时分配的 ID，即使首次保存时没有其他修改也一样。引擎先核对参与者的实际修改，再补入 ID。撤销和重做历史沿用该 ID，只改变 ID 的冗余步骤会被移除。显式调用仍只修改工作副本，直到发布才写回原件。首次保存的 Git 父快照仍是没有持久 ID 的原工程包。[快照校验](../../engine/src/package_workspace/draft/snapshot.rs)会拒绝恢复这个父快照，也会拒绝撤回首次写入 ID 的提交。

## 核查与局限

静态核查确认两种失败都经过同一处成员校验，并在源码中核对了以下回归断言。

- [工作区测试](../../engine/src/package_workspace/draft/tests.rs)中的 `tests/identity.rs` 覆盖两种清单归属、有无资源修改时的发布、写入失败，以及对未知归属或历史数据块被改动的拒绝。
- [会话测试](../../engine/src/session/drafts/tests.rs)中的 `tests/save_identity.rs` 分别在撤销写入 ID 之前和之后保留并重开共享草稿，检查受保护的音型版本、撤销和重做历史、保存授权，以及请求被拒后原工程包的字节。

这些测试已在 Windows 上用隔离工程包跑通。受影响的运行中会话能否恢复仍未验证。相关问题见[尚未保存工程 ID 时保留草稿](5523598c-e7cd-4dc6-88e5-8d74109127e5-temporary-package-draft.zh.md)和[为独立工程包读取内嵌素材](90ddeed3-a119-4e3d-a1c2-d0ebb4fbb471-draft-media-members.zh.md)。
