# 起音位置容易让人误以为已计入反向自动化

[English](d9d19435-f1a4-4b14-8af5-fc38d6c90d20-onset-reverse-automation.md) | 中文

## 触发条件与根因

设一个长一秒的正向片段有一条让全段反向播放的方向自动化轨道。源时间 0.25 秒处的边界在反向时对应 0.75 秒。[标记映射](../../engine/src/session/media/transients.rs)使用片段的静态方向，因此报告 0.25 秒。[播放映射](../../engine/src/audio/media/process.rs)则可以随时间切换方向。没有提示时，精确的跳转目标容易让人误以为标记已与处理后的声音对齐。

## 修正

检测仍按单一方向读取已准备的源素材。存在以该片段反向参数为目标的曲线时，[页面](../../protocol/src/media/transients.rs)将 `reverse_automation_ignored` 设为真。[预览控件](../../ui/src/arrangement/transients/controls.rs)在预览和已接受的位置旁持续显示警告，跳转后仍可见。仅设置静态反向不会触发警告。接受位置只保留本地标记，不改变播放，也不分割片段。

## 验证与边界

[元数据回归](../../engine/src/session/media/transients/tests.rs)已通过，覆盖静态反向、匹配的方向自动化、其他片段和增益自动化。[无窗提示检查](../../ui/src/arrangement/transients/tests.rs)核对提示文字和发出的跳转请求。首轮测试未处理 egui 纹理更新就释放了它。夹具现已按[无窗帧资源管理的修复方法](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.zh.md)在检查帧之前清空更新。复验时，`transient_reverse_warning_stays_visible_through_acceptance_and_seek` 在接受前、接受后和发出跳转请求后三次检查均通过。尚未验证音频分析、听感对齐和处理后的播放。
