# 替换为外部素材后撤销仍无法回存

[English](280dc694-6a30-480e-8ecc-56af2ec51efb-package-media-history.md) | 中文

## 症状与根因

修改源码可能引入容器无法表示的路径。撤销会恢复正文，资源池仍保留另一路径的历史版本。

## 修正

写入资源版本前及事务预演时检查[工程包清单](../../engine/src/session/managed.rs)。`relink_media_link` 仅可修复链接清单内已有的路径，原件长度和指纹必须匹配。若内容不同，请直接调用[素材编辑](../../engine/src/session/package_import.rs)。引擎在已有权限范围内复核外部文件，将核验过的副本内嵌，并记录声明中的边界，保留原来省略的值。浏览器可在导入时一并请求放置，使两项修改可同时撤销。普通文本事务仍不能导入外部文件。

## 回归与边界

`package_import_and_relink_retain_both_copies_and_declared_bounds` 和 `package_import_at_playhead_commits_one_undo_and_trims_to_the_end` 使用临时工程包、占位字节和模拟解码器通过测试，未渲染音频。

`package_session_guards_private_files_and_reopens_without_external_media` 比较拒绝前后的修订和池清单标记，再回存标题修改。不涉及解码或输入流。
