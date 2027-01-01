# 原生编辑器在内嵌前闪现独立窗口

[English](cde6e24a-ae3b-45dc-980b-93a436c1100d-embedded-editor-first-show.md) | 中文

## 触发条件与症状

从已验证的桌面端请求新开内嵌编辑器。Wrapper 还在准备布局时，独立窗口可能短暂出现并抢走焦点。用户主动选择**独立窗口**打开编辑器时，显示该窗口符合预期。

## 原因与修复

在桌面端测得目标区域之前，[VST2](../../engine/src/plugins/host/vst2/gui.rs)、[CLAP](../../engine/src/plugins/host/clap/gui.rs) 和 [VST3](../../engine/src/plugins/host/native/editor.cpp) 的窗口创建代码就调用了 `ShowWindow`。事后再发送隐藏请求，已经无法阻止首次显示。

在 `56f09253` 中，首次显示由[工作进程](../../engine/src/plugins/host/worker/rack.rs)控制。对于已获准的内嵌开窗请求，工作进程收到私有动作 `open_embedded`。窗口隐藏时仍可报告 `editor_metrics`，并拒绝聚焦。收到要求隐藏的显示区域时，窗口继续等待。[定位代码](../../engine/src/plugins/host/worker/placement.rs)在有效的可见区域内完成定位和裁剪后才显示窗口。显式打开独立窗口时仍正常显示。显示区域为 `null` 表示请求恢复独立窗口，定位失败时也可能尝试恢复。

[会话](../../engine/src/session/plugin_editor.rs)允许在 `control_plugin_editor` 的 `open` 和 `close` 动作中传入可选的非零 `embed_ticket`。只有已验证的桌面端才能请求延迟显示。票号本身不授予权限。取消一次新开窗时，连接、实例、代次和票号都必须匹配。迟到的取消请求无法关闭先前已打开的编辑器，也无法关闭首次定位请求获接收后已移交的编辑器。桌面端断线会取消尚未移交的内嵌开窗请求。

**最初的集成要求。** 私有 [IPC](../../engine/src/plugins/host/ipc.rs) 使用版本 14。[VST3 桥](../../engine/src/plugins/host/native/bridge.cpp)、[预检](../../engine/src/plugins/host/bridge.rs)和[加载器](../../engine/src/plugins/host/native.rs)都必须使用 `velto_vst3_editor_window_v2`。旧桥仍可能在创建窗口时就将其显示出来。在 `55451fdd` 上，桥接库仍须导出该函数，工作进程使用 [IPC 22](2e217b91-7944-4692-ad78-c560963d9055-note-layout-version.zh.md)。

## 校验与边界

静态核对确认三个提前显示窗口的调用均已移除。[工作进程模拟用例](../../engine/src/plugins/host/ipc/tests.rs) `embedded_editor_waits_for_visible_placement_and_can_restore_before_it` 检查隐藏时测量、无效定位、隐藏定位、聚焦、显式恢复和另一编辑器的状态。以 `embedded_editor_` 开头的[会话测试](../../engine/src/session/plugin_editor/tests.rs)覆盖授权、过期取消、断线和同组其他实例正忙的情形。

内嵌编辑器测试在集成后通过，未运行原生桥接二进制文件。Windows 上真实插件的首帧显示和前台焦点仍待验证。

相关案例 · [Wrapper 打开时的客户区尺寸不正确](849dd341-9616-4ee2-840d-37d14e6305a9-wrapper-client-size.zh.md) · [再次聚焦后，隐藏的编辑器仍不可见](7a11085d-114c-488e-9abe-ae00e5384986-hidden-editor-focus.zh.md)
