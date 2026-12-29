# 038 · egui 输入测试在断言后退出时中断

[English](038-headless-texture-delta.md) | 中文

## 症状与复现

无头帧可能已生成正确几何，却在释放时失败。琴键、鼠标和时间码测试都出现过相同现象。

## 原因与修复

夹具丢弃了原本由渲染后端消费的非空 `TexturesDelta`。无头测试先检查输出，再显式清空未使用的纹理更新。实际渲染路径不能照搬清空。

## 验证与边界

修正后的模拟输入和时间码用例通过。检查指定名称的用例确实执行，且后续帧能完成。这里只验证测试夹具的资源归属，未验证 GPU 上传。

核对位置 · [piano.rs](../../ui/src/keyboard/tests/piano.rs) · `07435dc` · `9cfbab0` · `8a9ed1c`

相关案例 · [010](010-timecode-stretched-frame.zh.md)
