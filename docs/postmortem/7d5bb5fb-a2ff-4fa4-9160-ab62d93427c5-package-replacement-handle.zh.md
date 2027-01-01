# Windows 拒绝替换已打开的工程包

[English](7d5bb5fb-a2ff-4fa4-9160-ab62d93427c5-package-replacement-handle.md) | 中文

## 症状与根因

两项工作区测试报拒绝访问。原版本在发布时仍持有读取句柄，即使内容比较成功，Windows 也可能拒绝重命名。

## 修正

[工作区存储](../../engine/src/package_workspace/storage.rs)在 Windows 上记录卷、文件标识与创建时间。回存前重新打开文件，核对文件身份和内容，发布前释放文件句柄。保留工作区独占锁。即使替换文件与原文件逐字节相同，也要拒绝回存。

## 回归与边界

`c9ce9f7` 后 `package_workspace::tests` 原先失败的两项均通过，覆盖同字节替换和原位修改。使用本地临时文件，未验证网络共享。

## 独占创建工程包

统一用工程包新建工程后，首次打开在 Windows 上报共享冲突 32。写入句柄在发布后仍用作独占新建的凭据，而读取端禁止共享写入。`c17bd2c` 中的 [creation_receipt](../../engine/src/package_workspace/storage.rs) 在写入句柄仍有效时打开只读句柄，比对文件身份并检查发布路径。解包前释放写入句柄，保留只读凭据，直到引擎核验新工程及可能的一次性 Owner 认领。

`creator_claim_is_private_once_and_survives_a_package_reopen` 和 `moving_another_package_over_a_new_path_invalidates_the_creation_receipt` 已使用真实临时文件与内存 Actor 记录通过测试。工作区存续期间 `owner` 标记被锁定，`denied_visibility_change_preserves_edits_and_recovery_marker` 会在释放租约后才读取标记。未使用真实注册表。
