# 清理未用素材使包清单失效

[English](e24c1dc1-874b-4d96-ac7d-95223761fab1-package-purge-inventory.md) | 中文

## 症状与根因

清除最后一个引用会留下清单外的副本或多余的链接描述。只修改资源池还可能让包误报没有改动。

## 修正

[清理预览](../../engine/src/session/resources/purge.rs)列出候选。确认时重新计算方案，在写入及清除历史前拒绝媒体或池内保留项的清理。更改保护状态或执行安全清理后，只有实际发生了变更，才将工程标为待保存。绝不能删除链接原件。

## 回归与边界

`package_purge_preserves_media_and_link_inventory_before_any_write` 覆盖直接复制和软链接清单，`package_protection_and_source_only_purge_mark_only_real_changes_dirty` 检查待保存标记。只用合成文件。
