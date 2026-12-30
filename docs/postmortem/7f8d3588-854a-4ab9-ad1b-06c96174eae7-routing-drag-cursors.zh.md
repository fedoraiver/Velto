# 接线时在可用和禁止连接的输入端显示系统指针

[English](7f8d3588-854a-4ab9-ad1b-06c96174eae7-routing-drag-cursors.md) | 中文

## 症状与原因

从输出端拖动连线，依次经过可连接的输入端、禁止连接的输入端和空白处。[连线预览](../../ui/src/patchbay/paint.rs) 直接设置了系统复制和禁止图标。即使启用了 Velto 指针，[指针处理逻辑](../../ui/src/cursor.rs) 也会保留这两个系统图标。

## 修复与验证

按住主按钮期间，根据[已校验的拖动状态](../../ui/src/patchbay.rs) 请求复制、禁止或移动图案。该请求优先于画布标记，并保留对应的系统回退图标。松开按钮即结束指针请求，无论是否产生路由命令。

静态检查确认了捕获与释放路径。定向格式与空白检查已通过。联编后通过了内存模拟[接线测试](../../ui/src/patchbay/tests.rs) `routing_drag_uses_themed_copy_forbidden_and_move_cursors`。系统指针合成仍未实测。

另见[数值框和浮窗手势](dcbf05c3-4fbf-485b-84b4-77e838603809-egui-window-cursors.zh.md)。
