# 冻结媒体行的源码提示

[English](1bfcf4b0-59e4-4d98-ae4a-18b9a95ef03a-frozen-media-source-hints.md) | 中文

冻结媒体时，原片段以 `frozen_media_clip` 行保留。[源码编辑器](../../protocol/src/source/assistance.rs)只识别当前媒体行和冻结音型行，导致悬停时找不到原素材的声明，补全时也没有对应的 ID。

在轨道上下文中注册冻结媒体行，按当前媒体行相同的字段位置解析素材 ID。两者共用[选项高亮](../../protocol/src/source.rs)，包括 `muted`。只有未冻结的片段语法提供版本后缀。

[文本测试](../../protocol/src/source/tests.rs) `frozen_media_assistance_keeps_the_source_but_disallows_a_version_suffix` 检查悬停、补全、关键字和版本提示的排除。静查已对照冻结行确认字段位置，在 Apple 芯片上，`c00a5762` 的隔离测试通过。尚未验证原生编辑器渲染。
