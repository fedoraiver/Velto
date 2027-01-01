# 包审核拒绝了参数宏和轨道版本编辑

[English](bbaf7885-c2e9-4f09-b5af-4213399fcca8-package-macro-operations.md) | 中文

## 触发条件与根因

清单只包含一条 `edit_parameter_macro` 或 `edit_track_version` 时，即使声明了 `project.write` 且编辑项未附带修订号，也无法通过审核。[包校验工具](../../tools/packages.py)在安装前检查自己的操作列表。[事务解码器](../../engine/src/transaction.rs)已经接受这两种编辑，但工具的列表漏掉了它们。

## 修正与验证

将两项操作加入列表。修改参数宏定义时应单独提交，轨道版本编辑可与普通编辑合并提交。引擎仍会校验完整事务，包括对 `macro:` 地址的写入，并根据当前目标[复验插件权限](../../engine/src/automation/mod.rs)。

静态比对确认解码器包含这两项操作。[清单回归测试](../../tools/test_packages.py)检查合法编辑、缺少权限、编辑项附带修订号及混合批次。[事务测试](../../engine/src/session/parameter_macros/tests.rs)覆盖整批拒绝的行为。隔离运行的清单测试已用合成 JSON 通过。本次未运行事务测试或安装扩展包。

另见 [Rust 动作权限](72e25067-51d0-4d01-a015-30d2f655fc39-rust-action-grants.zh.md)。
