# 时间码边框撑满增高的传输栏

[English](fbb47d36-171f-4e42-8c67-fe41c611dee2-timecode-stretched-frame.md) | 中文

## 症状与复现

调整高度或停靠后，拍位读数纵向拉长，旁边按钮仍然居中。排查时同时看背景矩形和文字。

## 原因与修复

居中横排把整行可用高度传给了标签外框。使用主题字体测量文字，计入主题描边和固定内边距（左右各 8 点，上下各 3 点），再将该矩形放到父区域中央。主题预览使用同一尺寸规则。

## 验证与边界

`transport_timecode_frame_keeps_its_size_and_stays_centered_as_the_strip_grows` 与 `narrow_theme_preview_keeps_the_timecode_on_one_line` 通过。断言核对布局边界，未检查 GPU 像素。

核对位置 · [style.rs](../../ui/src/theme/style.rs) · `1947c21` · `8a9ed1c`

相关案例 · [编辑区空隙露出系统箭头或工字形指针](1f2f06d1-13ff-4d32-b853-de720fcfdcc9-cursor-client-gaps.zh.md) · [egui 输入测试在断言后退出时中断](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.zh.md)
