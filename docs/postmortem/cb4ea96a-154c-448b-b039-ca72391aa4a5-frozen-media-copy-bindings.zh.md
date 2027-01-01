# 复制冻结轨道时要重新绑定所有放置实例

[English](cb4ea96a-154c-448b-b039-ca72391aa4a5-frozen-media-copy-bindings.md) | 中文

## 触发条件与根因

一条轨道可以同时保留当前冻结结果、冻结前的 MIDI 和媒体实例，以及另一个已保存版本。[轨道复制](../../engine/src/edit.rs)为实例分配了新 ID。[重建绑定](../../engine/src/edit/track_versions/bindings.rs)时，计数包含所有保留的实例，但建立新旧 ID 映射时漏读了 `frozen_media_clip` 行。完整性检查因此会拒绝复制，并报告 “Missing placements on the duplicated track.”

## 修正

重建绑定时读取两种冻结行。冻结媒体区域按媒体字段布局解析，让复制出的增益曲线指向新 UID。[解析器](../../engine/src/format.rs)只允许未冻结的行带版本选项。解冻前，原始实例仍与冻结结果一起保留。

## 验证与限制

[合成工程复制用例](../../engine/src/edit/track_versions/tests.rs) `track_versions_copy_rebinds_frozen_media_alongside_an_inactive_version` 在 macOS arm64 上通过。它核对当前冻结结果、两行冻结实例、已保存的另一版本、副本的媒体源和曲线目标，并确认冻结媒体区域不能指定版本。该用例只解析文本，未验证播放或真实媒体。

另见[冻结的媒体仍持有 ARA 引用](112427a5-4a18-48fa-9524-e122f48e5f10-frozen-media-ara-references.zh.md)。
