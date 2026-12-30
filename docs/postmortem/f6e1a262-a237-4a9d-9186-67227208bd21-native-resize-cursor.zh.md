# 混音台推子或停靠分隔线显示 Windows 调整大小箭头

[English](f6e1a262-a237-4a9d-9186-67227208bd21-native-resize-cursor.md) | 中文

## 症状与复现

悬停在通道增益推子帽上，再拖出控件边界。在钢琴卷帘上方的分隔线和车道分隔线处重复操作。把浏览器和编排之间的竖向分隔线拖到画布上。对比拖动、释放和编辑文本时的指针。

## 原因与修复

控件直接请求系统调整大小图标，指针收尾逻辑会保留这类图标。改为在收尾前按活动轴登记语义请求，上下移动用力度图形，左右调节用拉伸图形。同时检查编辑状态和指针捕获，防止取消后残留拖动指针。保留文本输入、输入法、原生窗框和关闭自定义指针的逻辑。

[layout.rs](../../ui/src/layout.rs) 的竖向分隔线此前仍直接请求 Windows 左右箭头，旧测试甚至要求没有主题指针图像。现在这条分隔线也通过调宽控件共用的路径请求拉伸图形。捕获期间保持该图形，取消或失焦时释放。

## 验证与限制

分隔线裁剪、焦点、释放和取消的模拟测试已通过。用 `vertical_dock_divider_keeps_stretch_over_canvas_until_release` 和 `dock_dividers_stop_resizing_on_escape_or_focus_loss` 检查两条轴线。控件回归用例为 `music_controls_keep_their_axis_cursor_and_commit_only_on_release`。未实测 Windows 原生指针切换或设备交互。

源码 · [cursor.rs](../../ui/src/cursor.rs) · [edit.rs](../../ui/src/music_controls/edit.rs) · `1f152b9` · `dccda39`

相关案例 · [编辑区空隙露出系统箭头或工字形指针](1f2f06d1-13ff-4d32-b853-de720fcfdcc9-cursor-client-gaps.zh.md)
