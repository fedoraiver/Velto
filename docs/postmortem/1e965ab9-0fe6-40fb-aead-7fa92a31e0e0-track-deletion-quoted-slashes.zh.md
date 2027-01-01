# 删除轨道时可能把部分标签文字留作注释

[English](1e965ab9-0fe6-40fb-aead-7fa92a31e0e0-track-deletion-quoted-slashes.md) | 中文

## 触发条件和原因

删除一条[版本名称](../../engine/src/format/track_versions.rs)或[键位注释](../../engine/src/format/key_map.rs)中含有 `//` 的轨道。[删除逻辑](../../engine/src/edit.rs)只在轨道首行跳过了引号内的文字。处理后续行时，它保留了从第一对斜杠开始的所有内容，导致部分已删除的标签文字残留在项目中。

## 修复

对待删除轨道中的每一行都使用现有的 `code` 扫描函数。它会跳过字符串内的转义引号和斜杠。仅保留真正的注释及其原有换行符。

## 验证和边界

静态检查确认两个带引号的字段都允许斜杠。[文本回归测试](../../engine/src/edit.rs) `deleting_track_retains_only_unquoted_comments` 比较删除后的完整 CRLF 文档并重新解析结果。它覆盖转义引号、紧邻正文的注释、独立注释行和未改动的第二条轨道。在 Apple 芯片上，`c00a5762` 的这项测试通过。尚未在完整会话中验证撤销。
