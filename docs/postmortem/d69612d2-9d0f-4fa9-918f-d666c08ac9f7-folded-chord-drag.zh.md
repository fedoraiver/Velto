# 折叠音阶下拖动和弦破坏可见间隔

[English](d69612d2-9d0f-4fa9-918f-d666c08ac9f7-folded-chord-drag.md) | 中文

## 症状与复现

选择相邻音程不等的音符，整体拖动一行。统一半音偏移可能让某个音符落到隐藏音高。

## 原因与修复

折叠行是 MIDI 音高的视图。每个出现实例分别从原可见行换算到目标音高，把结果放进同一事务。更改标签应独立于音高身份。

## 验证与边界

`folded_chord_drag_uses_one_transaction_for_different_semitone_steps` 核对不同音高偏移。边界音高和豁免的键位切换键需分开检查。只使用音符元数据。

核对位置 · [tests.rs](../../ui/src/arrangement/piano/scale/tests.rs) · `f72e568` · `7654cda`

相关案例 · [卷帘点击误操作其他音符或编辑区](fc6c38a2-de85-4b02-b158-8989434a8a2d-roll-delete-target.zh.md) · [自由绘制仍受网格最短时长限制](87716eb9-4ebf-4d8c-a545-18d0f5adf6e3-free-draw-grid-floor.zh.md)
