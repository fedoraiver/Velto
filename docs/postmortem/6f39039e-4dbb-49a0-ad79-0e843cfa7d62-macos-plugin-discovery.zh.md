# 已验证的 Mac 桌面端无法查找插件

[English](6f39039e-4dbb-49a0-ad79-0e843cfa7d62-macos-plugin-discovery.md) | 中文

## 现象与原因

在搭载 Apple 芯片的 Mac 上，引擎已支持查找插件，但即使已验证的桌面端具备权限，`list_plugins` 仍返回 `can_discover: false`。[会话层](../../engine/src/session.rs)仍然只允许 Windows x64。[目录面板](../../ui/src/plugins/folders.rs)据此判定无权查找插件，阻止了查找请求。

## 修正

结合[引擎的平台判断](../../engine/src/plugins/mod.rs)和参与者的当前权限确定能否查找。只有已验证的桌面端才能收到查找控制字段。执行请求时再次检查权限和目录版本。另见[查找范围与当前显示的目录不一致](4414a9d2-4f4b-451f-813b-470ad1970a0a-stale-discovery-folders.zh.md)。

**需求变更。** [Audio Unit](../audio-units.zh.md) 仅在 macOS arm64 上可用。即使禁用全部目录，默认查找范围仍包含系统注册项。启动时显式指定目录会排除注册项。Windows 离线保留已有的 Audio Unit。

## 验证与限制

使用临时工程和模拟回复，以下四项定向检查均在 macOS arm64 上通过。

- [会话](../../engine/src/session/plugin_editor/bindings.rs) — `audio_unit_default_scope_requires_the_verified_desktop_without_scanning` 检查客户端和连接身份。
- [目录](../../ui/src/plugins/folders.rs) — `audio_unit_registry_is_independent_of_folders_and_never_starts_a_scan` 检查禁用全部目录时的请求。
- [扫描](../../ui/src/plugins/scan/tests.rs) — `audio_unit_scan_button_requires_desktop_access_and_pins_the_registration` 检查权限和指纹。
- [启动](../../ui/src/plugin_launch/tests.rs) — `audio_unit_cold_launch_never_runs_registration_metadata_or_opens_a_native_editor` 检查仅有元数据时无法启动工作进程。

这些检查未查询系统注册表、运行已安装的插件、打开音频设备或在 Windows 上执行。
