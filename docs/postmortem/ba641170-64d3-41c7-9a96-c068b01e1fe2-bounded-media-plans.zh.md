# 大文件和重叠片段超出播放预算

[English](ba641170-64d3-41c7-9a96-c068b01e1fe2-bounded-media-plans.md) | 中文

## 现象与原因

即使路径已获授权，播放读取器也会拒绝超过 256 MiB 的 WAV。同一素材只加载一次，两个重叠实例却可能超出计划预算。播放和收集原先都要整文件读取，计划在预混前还要累计每个实例的调度帧数。

## 修改

读取器现在支持容器 32 位长度字段的完整范围。[工程包清单](../../engine/src/package/inventory.rs)和[链接清单](../../engine/src/package/links.rs)仍将每个文件限制在 256 MiB 以内。导入和收集仍按整文件读取。[为播放读取素材](../../engine/src/media/access.rs)时，引擎使用同一文件句柄两次核对原件。大文件使用匿名副本，每次读取数据页都要校验该页摘要。[素材池](../../engine/src/audio/media.rs)统计仍有引用的快照，包括为了重试导出而保留的快照。同一 ID 重新加载后，原任务仍使用原来的快照。

超出计划阈值后，[后台预读线程](../../engine/src/audio/media/stream.rs)最多提前混合四页，实例顺序和绝对偏移与短计划一致。跳转后若新计划仍需流式读取，才会新建窗口。数据页未及时就绪会导致停播。[离线写入器](../../engine/src/audio/wav.rs)可以等待，并在写入每个数据块前检查错误。各项存储限制见[用户手册](../guide.zh.md)。

## 验证

Windows x64 上的 `streamed_media_` 检查使用虚拟 WAV 和 AIFF 布局、无音频内容的字节标记和页面编号，均已通过。[素材测试](../../engine/src/audio/media/tests.rs)覆盖声明数据量超过 256 MiB 的虚拟 WAV 文件头、缺失的素材、同一 ID 下的素材替换和两个同时存在的窗口。预读线程只推进片段开始前的空白区。另有[工程包检查](../../engine/src/package/tests.rs)验证声明大小和素材合计额度，均已通过。大文件准备耗时、临时磁盘压力、实时预读期限和渲染结果的逐采样一致性仍未实测。

相关案例 · [循环边界](d4c89112-a481-4755-a91b-3d2414783e79-media-loop-boundaries.zh.md) · [已替换的预读线程](1b1fb870-a7a0-4e58-a28c-12fcb090d1fd-retired-media-producers.zh.md)
