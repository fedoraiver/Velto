# 命令目录测试使用了无效的轨道版本操作

[English](91dcd4de-95cc-4e9b-b117-2b07f09e9cf5-track-version-catalog-example.md) | 中文

## 触发条件与原因

轨道版本加入命令目录后，[`every_schema_dispatches`](../../engine/src/api.rs) 无法反序列化 `edit_track_version`。测试生成字符串时只从顶层 `enum` 读取候选项，因此给 `action` 填入了占位字符串 `value`。[TrackVersionAction](../../protocol/src/track_versions.rs) 只接受 `create`、`duplicate`、`activate`、`rename` 和 `delete`。

## 修正

测试把 `track` 设为 `keys`，把 `action` 设为 `create`，并提供名称 `Alternate`。[创建版本](../../engine/src/edit/track_versions.rs)需要名称，部分其他操作可以省略。公开的命令结构和处理逻辑保持不变。

## 验证

最初在 macOS 上重新编译引擎后，`api::tests::every_schema_dispatches` 成功反序列化目录中的示例，`api::tests::catalog_describes_network_edits_and_requires_explicit_tag_deletion` 也通过了。这两项测试检查命令结构并反序列化请求。[轨道版本会话测试](../../engine/src/session/track_versions/tests.rs)另用临时工程验证了创建、历史操作和重新打开。在 `55451fdd` 上，这两项目录测试和 `session::track_versions::tests` 中五项选定的会话测试均在 Windows x64 和 macOS arm64 上通过。该轮没有运行内嵌素材准备测试。真实客户端仍待验证。
