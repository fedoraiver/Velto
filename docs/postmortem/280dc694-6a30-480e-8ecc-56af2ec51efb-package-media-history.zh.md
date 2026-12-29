# 替换为外部素材后撤销仍无法回存

[English](280dc694-6a30-480e-8ecc-56af2ec51efb-package-media-history.md) | 中文

## 症状与根因

修改源码可能引入容器无法表示的路径。撤销会恢复正文，资源池仍保留另一路径的历史版本。

## 修正

写入资源版本前及事务预演时检查[工程包清单](../../engine/src/session/managed.rs)。`relink_media_link` 仅可修复链接清单内已有的路径，原件长度和指纹必须匹配。直接复制包或内容不同的情况请使用文件夹副本。

## 回归与边界

`package_session_guards_private_files_and_reopens_without_external_media` 比较拒绝前后的修订和池清单标记，再回存标题修改。不涉及解码或输入流。
