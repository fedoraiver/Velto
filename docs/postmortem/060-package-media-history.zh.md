# 060 · 替换为外部素材后撤销仍无法回存

[English](060-package-media-history.md) | 中文

## 症状与根因

修改源码可能引入容器无法表示的路径。撤销会恢复正文，资源池仍保留另一路径的历史版本。

## 修正

在写入资源版本前检查[工程包清单](../../engine/src/session/managed.rs)，事务预演也要检查。同内容用 `relink_media_link` 修复。不同内容先用直接复制的文件夹副本。

## 回归与边界

`package_session_guards_private_files_and_reopens_without_external_media` 比较拒绝前后的修订和池清单标记，再回存标题修改。不涉及解码或输入流。
