# 命令目录遗漏必填参数的类型

[English](74e986d1-9a2c-4f71-9a36-f2f3222f46f7-command-input-types.md) | 中文

## 复现

按完整名称运行 `api::tests::every_schema_dispatches`。Windows 的 MIDI 和调制构建以及 macOS 的参数宏构建均在 `edit_network.network` 处发现只有描述、没有类型。读取 `describe` 的客户端无法获知节点、边、组和设备的字段。静态检查还发现，`set_snapshot_tag.commit` 未声明可传提交 ID 或显式的 `null`。

## 原因与修正

会话检查调用者之前，两个[命令字段](../../engine/src/api.rs)都用 `serde_json::Value` 保存输入。直接从这个存储类型生成目录会丢失输入规则。保留原先的检查顺序，先[核对网络修订](../../engine/src/session/plugin_history/devices.rs)再解析替换内容，先[检查标签管理权限](../../engine/src/session/versions.rs)再解释删除请求。

使用[严格的编辑类型](../../protocol/src/network.rs)生成网络参数结构，设备字段也沿用读取编辑请求时的类型。目录测试用节点、边和组均为空数组的完整请求验证移除操作。标签的提交字段保持必填，声明字符串和空值两种形式。省略字段绝不能触发删除。

## 验证与边界

Windows x64 和 macOS arm64 均在 `566bd9f2` 上完成了引擎离线构建和测试编译。`api::tests::every_schema_dispatches` 和 `api::tests::catalog_describes_network_edits_and_requires_explicit_tag_deletion` 在两端都各命中一次并通过。第二项检查网络参数结构能否独立使用、是否声明拒绝未知字段，以及两种标签取值和省略字段的行为。这些检查只读取目录和解析请求，未执行网络编辑、修改 Git 标签或运行外部客户端。
