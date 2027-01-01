# 轨道冻结后素材仍未准备

[English](68547ab5-bba6-458e-9665-5e123cfa0d9c-unprepared-track-freeze.md) | 中文

## 症状与根因

冻结完成后，磁盘上已有 WAV，工程里也有替换片段，会话却仍报告新素材未准备。`e5f7515` 之前，[commit_consolidation](../../engine/src/exports/consolidate.rs) 检查输出路径指向文件后便提交编辑。事务收到的冻结信息只有轨道 ID。停用乐器片段时，会话没有收到已准备的采样数据。素材引用本身不会授予文件读取权限。

## 修正

从 `e5f7515` 起，[后台任务](../../engine/src/audio/wav.rs)用生成的字节准备素材，返回 `FreezeOutput`。引擎核对结果是否与提交时的素材源和目标一致。发布成功后，[save_with_publication](../../engine/src/session.rs) 先安装已准备的素材，再安装更新后的工程。撤销会移除准备状态，重做能直接恢复，无需读取任意路径。

在 `copy` 和 `symlink` 两种模式下，生成的 WAV 都嵌入工程包。重新打开时，[restore_package_freezes](../../engine/src/session/media.rs) 只选择当前片段引用的素材源，其 `frozen_<nonce>` ID 必须与已登记的 `Media/freeze_<nonce>.wav` 成员匹配。[工作区读取逻辑](../../engine/src/package_workspace/freeze.rs)用包内记录的指纹核验内容。历史版本仍然保留，不会当作当前素材加载。

## 需求变更

`f8c631a` 中的桌面过渡流程允许用户在冻结普通工程时选择新工程包。按新需求，用户统一从工程包进入，冻结时无需再选一次工程包。无论通过何种入口打开工程包，都需要修复素材未准备的问题。

## 回归与边界

静态核对[模拟后台任务的用例](../../engine/src/exports/freeze_tests.rs)确认，`package_freeze_embeds_prepares_and_reopens_in_both_modes` 检查提交、撤销、重做和重新打开后的准备状态。`refreeze_saves_new_member_without_overwriting_or_loading_the_retained_take` 检查重新打开后只有新版本处于活动状态。本次未重跑这些用例。模拟字节无法验证实际出声或播放质量。

相关案例 · [Windows 上工程包保存失败后残留新冻结文件](12933363-c1ec-41ff-b52f-969e9f942619-freeze-rollback-timestamp.zh.md)
