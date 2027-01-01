# 关闭窗口后工程包无法再次打开

[English](fc273f1b-bfc1-49ac-801a-47134331eeab-legacy-draft-recovery.md) | 中文

## 症状与原因

选择“不保存并关闭”后，下次启动可能报 `Uncommitted or changed workspace entry 'project.velto'`。关闭视口后，已经应用的修改仍在共享工作目录中。旧标记只能证明目录身份和路径，无法证明保存时的内容或编辑者身份。

## 修正

新需求将[关闭对话框](../../ui/src/titlebar/close.rs)的操作分为提交、保留、丢弃和取消。[恢复流程](../../engine/src/session/drafts/recovery.rs)让经验证的所有者选择隔离草稿或已保存的版本，保全原目录。Windows 上重新打开目录句柄以改名曾报错误 5。[移动目录](../../engine/src/package_workspace/recovery/isolate.rs)时改为释放内部租约，打开可改名的句柄，再与仍持有的目录句柄复核身份。

## 验证与限制

`preserve_moves_the_complete_home_once_without_publishing` 和 `legacy_recovery_needs_the_verified_owner_and_never_gains_publication_rights` 已在 Windows 临时工程包上通过。后者保留并重开恢复的草稿，确认它仍不能覆盖原包。未打开用户工作目录。

## Mac 上中断的工作区权限过宽

旧版本可能留下权限为 `0755` 的目录和权限为 `0644` 的所有者文件。[工作区私有性检查](../../engine/src/package_workspace.rs)会在恢复流程确认归属前拒绝这些条目。诊断现已说明应完整保留目录。不能自动修改权限，也不能从中发布。临时样例 `macos_legacy_permissions_leave_the_workspace_and_package_untouched` 已通过，核对了原始内容及权限。未尝试恢复真实工程。
