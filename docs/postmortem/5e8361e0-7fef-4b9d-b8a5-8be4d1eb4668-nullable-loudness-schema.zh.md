# 导出命令目录测试在可空字段外层查找对象约束

[English](5e8361e0-7fef-4b9d-b8a5-8be4d1eb4668-nullable-loudness-schema.md) | 中文

## 触发条件与原因

首次运行 `api::tests::loudness_catalog_and_requests_keep_settings_on_the_batch_only` 时，`additionalProperties` 断言失败。直接从 `loudness` 的外层模式取值返回了 `Null`，而断言期望 `false`。这是测试缺陷，请求接口未变。

[ExportLoudness](../../protocol/src/loudness.rs) 已使用 `anyOf` 要求目标响度或真峰值上限至少有一项为数值。[ExportBatch](../../engine/src/api.rs) 将这个对象设为可选项。[锁定版本的模式生成器](../../Cargo.lock)在外层通过 `anyOf` 允许对象或 `null`。未知字段和数值范围的约束都在对象分支中。

## 修复与验证

[命令目录回归](../../engine/src/api.rs)检查可以省略该字段，确认存在空值分支，再按类型选择对象分支。测试核对两个数值选项及其范围，再解析请求，确认选项属于批次。这样就不依赖各分支的顺序。

在 Windows 上重新编译后，按完整名称运行修正后的测试，结果通过。独立的[协议测试](../../protocol/src/loudness.rs)也已通过，覆盖有效选项、无效值和临时存储限制。尚未验证外部客户端如何处理此模式。
