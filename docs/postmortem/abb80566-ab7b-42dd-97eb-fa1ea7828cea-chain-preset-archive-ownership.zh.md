# 防止整链预设混入 ARA 归档

[English](abb80566-ab7b-42dd-97eb-fa1ea7828cea-chain-preset-archive-ownership.md) | 中文

## 触发条件与原因

ARA 归档和普通插件状态流可能共用同一个[内容存储区](../../engine/src/plugin_state/resources.rs)。字节数和摘要可以确认内容完整，却无法判定这些字节属于哪个对象。状态引用可能指向其他片段绑定的归档，复制出来的归档也可能在原有绑定移除后继续存在。

## 修正

保存或导入整链前，[会话](../../engine/src/session/chain_presets.rs)会将组件和控制器的摘要分别与当前工程的 [ARA 绑定](../../engine/src/ara_archive.rs)比对。[预设库](../../engine/src/session/chain_presets/library.rs)还会拒绝以 `VELTARA1` 开头的数据流，即使已没有片段引用它们。准备目标数据时会再次检查字节内容。这些检查无需启动插件。

## 核查与局限

两项[整链测试](../../engine/src/session/chain_presets/tests.rs)均在 macOS arm64 上通过。`bound_archive_digest_is_rejected_even_without_an_envelope` 将普通字节绑定到合成片段。`rejects_ara_envelopes_mismatched_state_and_non_library_paths` 提供没有绑定的归档标记。两项测试都不会打开真实文档，尚未验证原生恢复。

相关案例 · [线性整链预设可能被追加到混音网络源轨](1d566a11-3077-4101-89b9-ebceb1506858-chain-preset-network-ownership.zh.md)
