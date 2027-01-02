# 对话框折叠后，标题栏下方仍有一条空白区域

[English](9f80e5f0-e43c-4b77-945f-e123274ba93e-folded-modal-height.md) | 中文

## 现象与原因

折叠“关闭工程？”对话框后，表单收起了，标题栏下方却留着一条深色空白区域。点击那里没有反应。对话框仍占据这块区域，遮罩收不到原本可以取消提示的点击。

[`modal_title`](../../ui/src/widgets/modal.rs) 为标题行分配空间后，egui 的布局游标已经越过标题行及其下方的间距。此时调用 `set_min_height` 会再次预留一行标题的高度，即使正文完全收起也一样。对话框采用弹出框样式，动画却用普通窗口的边距估算正文高度。

## 修复

用展开时的对话框高度减去 `frame.outer_rect(row).height()`，得到包含间距的正文高度。折叠过程中，将布局下沿设在 `row.bottom() + body_height * openness`。展开程度降至零时，布局恰好止于标题行底部。[标题栏填充色](../../ui/src/widgets.rs)覆盖弹出框的内边距，外面只留边框。

标题栏仍可拖动、折叠和关闭对话框。模态遮罩继续拦截对工作区的点击。点击遮罩会取消[关闭工程提示](../../ui/src/titlebar/close.rs)。[工作区恢复对话框](../../ui/src/draft_recovery.rs)会忽略这次点击，既不会关闭提示，也不会恢复草稿。

## 验证

静态检查确认，除上述两个对话框外，[重置偏好设置](../../ui/src/preferences/navigation/reset.rs)、[轨道组](../../ui/src/arrangement/track_groups.rs)、[路由](../../ui/src/panels/routing.rs)、[插件放置](../../ui/src/plugins/placement.rs)和[乐谱对话框](../../ui/src/score/exchange.rs)都调用同一个标题栏函数。函数返回 false 时，各处均跳过正文。

[中文关闭工程提示测试](../../ui/src/titlebar/close/tests.rs)核对对话框范围是否等于标题栏填充区域加上边框。测试在填充区域下方 8 点处点击，预期提示关闭、不发出请求，工程仍标记为未保存。

[工作区恢复测试](../../ui/src/draft_recovery/tests.rs)在启用和禁用动画时分别检查填充区域、点击范围、模态层、拖动和展开。另一个用例检查点击 × 时是否只关闭视口，保留待处理的恢复选项。三项定向测试均在 Windows 上通过，使用 egui 模拟输入，未操作真实桌面。

相关问题还包括[非活动窗口的标题栏配色](eec6b4da-b7ce-49d4-aa52-4269a417b17c-window-title-fill.zh.md)和[折叠后宽度过大](1e6cc819-1071-404e-b71d-a2d2d06acc83-folded-wrapper-width.zh.md)。
