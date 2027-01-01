# 链接修复的历史步骤漏填了轨道版本选区字段

[English](f9a8e406-256e-4e07-a44d-d1d43312cadf-relink-version-focus.md) | 中文

## 触发条件与原因

批量重链与轨道版本两个分支单独编译都通过，合并后构建引擎时，[链接发布代码](../../engine/src/session/media/relink/publication.rs)报出 Rust 错误 `E0063`。轨道版本给[历史步骤](../../engine/src/session/history.rs)增加了 `version_focus` 字段。链接修复只改链接清单，工程原文保持不变，因此它在[常规保存流程](../../engine/src/session.rs)之外自行构造历史步骤。这处构造漏填了新字段。

## 修正

记录链接修复时把 `version_focus` 设为 `None`。撤销和重做在两个栈之间移动同一个步骤。只有[提交后改变选区的轨道版本操作](../../engine/src/session/track_versions.rs)才需要记录操作前后的选区。扩展历史步骤时，也要检查保持原文不变的操作如何构造步骤。另见[多客户端之间的选区归属](d2b7a7f1-7b9f-40d5-8f06-1f96a9476b89-track-version-focus.zh.md)和[工作副本重建后的修复历史](6f40a16b-f1cc-4f20-a9cc-88e6cf10c731-relink-checkout-history.zh.md)。

## 验证

重新编译后，macOS 上的隔离[重链测试](../../engine/src/session/media/relink/tests.rs)通过。`batch_relink_shared_link_conflicts_and_unrelated_same_source_history_are_safe` 检查了修复、撤销和重做后选区字段都为空。`batch_relink_protects_inactive_ara_aliases_and_expires_on_version_switch` 验证了非当前版本的 ARA 绑定会保护同一缺失链接的两个别名，切换版本后旧预览失效。测试仅使用临时目录和标记字节。Windows、真实客户端和插件仍待验证。
