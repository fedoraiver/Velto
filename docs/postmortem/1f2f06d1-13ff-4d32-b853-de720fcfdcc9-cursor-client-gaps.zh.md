# 编辑区空隙露出系统箭头或工字形指针

[English](1f2f06d1-13ff-4d32-b853-de720fcfdcc9-cursor-client-gaps.md) | 中文

## 症状与复现

轨道下方空白网格和曲线标签附近出现系统箭头。用户还报告偶发工字形指针，未捕捉到具体位置。

## 原因与修复

语义指针只覆盖了对象，漏掉周围客户区。按活动视口确定默认指针，更具体的命中要遵守裁剪。不能只用文本焦点判断悬停。真实输入区保留文本指针，系统窗框交给系统。后续 18 点图形是独立的视觉需求。

## 验证与边界

无头 egui 中的 `cursor_covers_every_panel_docked_maximized_and_detached` 及移出文本框、取消、热点测试通过。无法确认所有偶发工字形现象都有同一根因，系统光标合成仍需另验。

核对位置 · [cursor.rs](../../ui/src/cursor.rs) · `45eff49` · `96a70fb`

相关案例 · [时间码边框撑满增高的传输栏](fbb47d36-171f-4e42-8c67-fe41c611dee2-timecode-stretched-frame.zh.md)
