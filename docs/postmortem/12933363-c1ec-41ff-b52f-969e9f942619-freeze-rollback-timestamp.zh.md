# Windows 上工程包保存失败后残留新冻结文件

[English](12933363-c1ec-41ff-b52f-969e9f942619-freeze-rollback-timestamp.md) | 中文

## 触发条件与根因

在临时工作区反复使用同一成员名保存时，回滚失败。工程包因工程文本过期或资源清单不匹配而拒绝保存。随后清理步骤报告文件冲突，新 WAV 残留在 `Media` 中，导致下次无法再使用该路径。

[工作区发布逻辑](../../engine/src/package_workspace/freeze.rs)原先在重命名前记录临时文件的身份。受 Windows 时间戳隧道机制影响，新文件可能继承最近删除的同名目标文件的创建时间。即使文件 ID 和内容都相符，创建时间校验仍可能失败。

## 修正

在 `72cea8a` 中，`save_freeze` 将 `persist_noclobber` 返回的句柄和预期摘要传给 [Version::published](../../engine/src/package_workspace/storage.rs)。即使有人替换了该路径，句柄仍指向刚发布的文件。此时从句柄读取 Windows 创建时间。删除前重新核对工作区租约、素材目录、文件身份、创建时间和摘要。校验失败时保留文件，同时报告保存和回滚错误。

## 回归与边界

[freeze_rejects_conflicts_and_rolls_back_only_its_new_member](../../engine/src/package_workspace/tests.rs) 使用同一文件名，依次模拟文本过期、资源清单指纹缺失和指纹错误。每次失败后，原工程包应保持不变，磁盘和工作区清单中都不应有新增成员。已占用目标路径的文件和外部对工程包的修改都应保留。若清理失败，断言现在会打印保存错误。

[package_freeze_rolls_back_text_and_index_on_late_save_conflict](../../engine/src/exports/freeze_tests.rs) 分别在已有和没有资源索引时模拟其他写入方改写工程包，检查对方写入的内容是否保留，以及会话的文本、索引指纹、修订号和历史是否恢复到原有状态。

静态核对确认回滚采用重命名后的文件身份。这些用例没有强制触发时间戳隧道机制。本次审查未确认是否在 Windows 上重复运行过测试。

相关案例 · [轨道冻结后素材仍未准备](68547ab5-bba6-458e-9665-5e123cfa0d9c-unprepared-track-freeze.zh.md) · [Windows 拒绝替换已打开的工程包](7d5bb5fb-a2ff-4fa4-9160-ab62d93427c5-package-replacement-handle.zh.md)

## 重复保存外层工程包

同字节替换被拒绝后，即使已放回原包，第一次保存成功，下一次仍可能提示工程包冲突。[普通保存](../../engine/src/package_workspace.rs)和[草稿发布](../../engine/src/package_workspace/draft/publish.rs)都沿用了重命名前的创建时间。现在两条路径都在替换期间保留同一文件的副本句柄，随后把[发布后的身份](../../engine/src/package_workspace/storage.rs)与已核验的摘要一起记录。若最终元数据查询失败，仍按暂存时的凭据严格校验。

[直连首次保存测试](../../engine/src/session/drafts/tests/save_identity.rs)在 Windows 上复现了第二次保存失败。修复后，未编辑和已编辑的工程包都通过了冲突拒绝、重试和无改动重复保存检查。真正的外部替换仍会被拒绝。测试没有强制模拟所有文件系统故障或断电。
