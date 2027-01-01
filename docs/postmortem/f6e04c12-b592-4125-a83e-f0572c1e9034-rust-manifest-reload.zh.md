# 清单重载后如何复核 Rust 动作

[English](f6e04c12-b592-4125-a83e-f0572c1e9034-rust-manifest-reload.md) | 中文

## 需求变化与风险

[本地清单](../automation.zh.md)支持 Rust 动作后，新增了整份清单的批准要求。单凭二进制文件的摘要，无法判断用户批准了哪些权限、是否同意向 MCP 公开动作。两类变化的表现不同。修改一项权限，重载后可能收回全部用户动作。把二进制文件替换为同大小的文件，动作可能仍在列表中，但下次调用会失败。

## 哪些检查结果可以复用

[动作注册表](../../engine/src/automation/registry.rs)先核对清单原始字节的摘要，再解析清单。定期重载时，只有动作目录正常且清单路径和摘要都未变化，才可以跳过 Rust 二进制文件的摘要计算。引擎仍会检查[文件及其大小](../../engine/src/automation/registry/extensions.rs)。每次调用时，[工作线程](../../engine/src/scripts/rust.rs)都会读取并核对即将执行的字节。

重载出错后，[引擎](../../engine/src/automation/mod.rs)只保留内置动作，并更新动作目录的代次。引擎在接收返回结果前会拒绝旧代次中尚未完成的任务。由于目录已失效，恢复原清单时必须重新核验文件。[延迟任务的原始桌面授权](b383084b-2226-472a-872c-a7019dca6593-deferred-draft-authority.zh.md)另有独立检查。

## 验证与局限

Windows x64 上适用的 5 项[清单测试](../../engine/src/automation/registry/tests.rs)均通过，筛选名为 `rust_manifest_`。隔离引擎加载了 [WebAssembly 示例](../../examples/rust-extension/src/lib.rs)、一个延迟返回的 Python 动作和一个宏。给清单中的 Rust 动作增添 `project.write` 后，重载移除了已公开的 MCP 工具，正在运行的 Python 任务也随之失效。恢复经审阅的文件后，原有权限恢复。

保持 WebAssembly 文件大小不变并修改其内容，调用被拒绝。再给清单添加一个空格，重载即收回授权。只恢复清单时，用户动作仍不可用，直到原二进制文件也恢复。随后宏可正常执行，撤销一次即可恢复工程文本。本次未验证仅适用于 Unix 的父目录符号链接测试，也未验证原生 DLL 正在执行时撤权的情形。
