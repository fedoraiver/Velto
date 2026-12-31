# macOS 直连保存依赖了 Windows 私有草稿存储

[English](9f658bb2-da5e-4863-8a26-8a75d9423e2b-macos-direct-history.md) | 中文

## 症状与原因

[引擎在 Apple Silicon 上构建成功](0a49b5de-aab2-4041-abcc-dd8d8a364008-portable-snapshot-tags.zh.md)后，直连会话可以编辑、撤销和重做。保存改动后的工程包时却返回 `denied`，错误为 `Cannot verify the private draft store.`。[Git 历史](../../engine/src/session/versions.rs)通过[受管草稿存储](../../engine/src/session/draft_store/platform.rs)定位仓库。正式构建在 Windows x64 以外的平台会拒绝这项请求。单元测试提供了临时根目录，因而没有发现问题。

## 修复

macOS 直连会话在 `$HOME/Library/Application Support/Velto/Versions` 下[定位本机历史目录](../../engine/src/session/versions/macos.rs)。检查目录所有者和权限，逐级打开子目录且不跟随符号链接，以 `0700` 权限创建缺失目录。保留按工程包路径和工程 ID 划分历史的逻辑、[Git 发布顺序](../../engine/src/session/managed.rs)以及受管草稿的保护机制。若目录无法通过校验，保存会在替换工程包之前失败。

## 验证与边界

[正式引擎测试](../../engine/tests/macos_direct.rs)确认历史路径被重定向时工程包保持原样。移除符号链接后，同一修订号保存成功，重开后 Git 分支仍指向同一提交。目录测试还拒绝了其他用户可写的父目录。在 Apple Silicon 上，用 `get_context` 确认通过端口直连的原生 GUI 跟上了编辑、撤销和重做后的各个版本。原先有工程 ID 和没有工程 ID 的两种情况都保留了注释和 CRLF 换行。这些检查使用独立的临时主目录，未覆盖受管会话、设备、插件或其他操作系统。
