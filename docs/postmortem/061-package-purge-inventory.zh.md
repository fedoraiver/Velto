# 061 · 清理未用素材使包清单失效

[English](061-package-purge-inventory.md) | 中文

## 症状与根因

清除最后一个引用会留下清单外的副本或多余的链接描述。只修改资源池还可能让包误报没有改动。

## 修正

根据当前清单[预检清理操作](../../engine/src/session/resources/purge.rs)。先拒绝会损坏清单的候选，再允许修改正文、历史或文件。保护和安全清理有实际变化时标为待保存。绝不能删除链接原件。

## 回归与边界

`package_purge_preserves_media_and_link_inventory_before_any_write` 覆盖直接复制和软链接清单，`package_protection_and_source_only_purge_mark_only_real_changes_dirty` 检查待保存标记。只用合成文件。
