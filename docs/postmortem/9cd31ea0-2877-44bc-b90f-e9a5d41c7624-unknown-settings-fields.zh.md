# 已淘汰的主题字段导致桌面设置无法加载

[English](9cd31ea0-2877-44bc-b90f-e9a5d41c7624-unknown-settings-fields.md) | 中文

## 现象与原因

当设置文件包含 `desktop.theme.reduced_motion` 时，即使当前开关的值有效，也会出现 `unknown field reduced_motion`。[引擎](../../engine/src/settings.rs)把桌面设置作为 JSON 读取，只校验其中部分设置。[桌面端](../../ui/src/preferences.rs)随后使用严格的[外观模型](../../ui/src/theme.rs)解码整个对象。扁平化主题中多出的一个键会导致整份桌面设置被拒绝。对于备份设置等更早接受校验的部分，未知键可能在引擎中就阻止加载。

## 需求变更与修复

按新要求，Velto 必须从键集合固定的设置对象中删除未知字段，再写回设置。动画只受 `desktop.theme.interface_animations` 控制，默认值为 `true`。旧值不影响结果。显式导入主题和预设时仍严格校验。

[设置读取器](../../protocol/src/settings.rs)依据 Serde 字段名清理候选数据，包括数组和映射中的结构体。保留动态键、扩展字段、动作参数和用户明确清空的绑定。模型使用扁平化、标签或自定义解码时，要单独处理被缓冲的字段。写回时只保留候选数据中原有的字段，避免默认值和界面归一化结果覆盖无关选择。

[引擎读取器](../../engine/src/settings/cleanup.rs)拒绝重复键和无效值。引擎可以完整校验候选数据时，会先暂存文件，替换前复核原始内容。否则由[桌面同步线程](../../ui/src/preferences/cleanup.rs)校验同步得到的桌面设置，并通过 `set_settings` 携带原始 `settings_version` 提交需要的清理。同步线程在重连时保留失败或未获确认的写入记录，避免重复提交。[启动页](../../ui/src/start_page/local.rs)读取主题时不写入设置。

等待桌面端校验时，其他操作可能会保存语言或最近使用的路径。此时只更新原文档中本次请求修改的部分。回归测试 `settings_cleanup_unrelated_save_does_not_commit_unvalidated_changes` 检查动画开关值无效时，切换语言是否保留磁盘上待清理的字段。

## 检查与局限

按主题声明字段进行的模型模拟复现了旧键被拒绝的现象，无论当前开关是否存在。八组临时文件用例在清理和重开后均保留了当前开关或其默认值、其他设置和空绑定。三组 JSON 损坏或已知值无效的输入、一次并发修改和一次模拟写入失败均保留了原始或更新后的文件内容。定向 Rust 格式检查和 Git 空白检查通过。

协议、引擎和[桌面回归测试](../../ui/src/preferences/cleanup/tests.rs)统一使用 `settings_cleanup_` 过滤。联编后测试均通过，覆盖 Rust 反序列化与隔离设置。未使用原生窗口或真实用户配置。
