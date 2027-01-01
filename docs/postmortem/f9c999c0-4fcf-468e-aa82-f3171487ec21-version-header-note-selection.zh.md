# 版本请求成功前就可能清空音符选区

[English](f9c999c0-4fcf-468e-aa82-f3171487ec21-version-header-note-selection.md) | 中文

## 触发条件和原因

在钢琴卷帘中选中音符，从轨头请求复制版本。通用轨头处理逻辑一生成命令就清空选区。右键菜单甚至可能在打开时就清空选区。如果引擎拒绝请求，原片段仍处于活动状态，所选音符却全部取消选中。即使切换成功，也没有选区可供记忆。

## 修复

在当前轨道打开版本菜单或发出 `edit_track_version` 时，[编排区](../../ui/src/arrangement.rs)保留当前音符选区。[版本选区逻辑](../../ui/src/arrangement/track_versions/selection.rs)读取下一份工程快照，只有当前版本变化时才保存旧选区。恢复时必须匹配工程、轨道、版本和片段放置 UID。[钢琴卷帘](../../ui/src/arrangement/piano.rs)按新顺序查找仍然存在的音符实例 ID。

[哪条连接拥有片段焦点](d2b7a7f1-7b9f-40d5-8f06-1f96a9476b89-track-version-focus.zh.md)由引擎单独处理。另见[取消轨道拖动](c1820081-ff03-4365-a2b6-921653909a57-track-drag-selection.zh.md)。

## 验证和边界

[轨头模拟测试](../../ui/src/arrangement/track_versions/header_tests.rs)发出一次复制请求，保持工程快照不变，再打开轨头菜单。[选区测试](../../ui/src/arrangement/track_versions/tests.rs)覆盖松开鼠标时修订已过期、音符重排、原索引处的音符被替换以及切换工程。三项无窗测试均已通过。尚未验证原生指针输入。
