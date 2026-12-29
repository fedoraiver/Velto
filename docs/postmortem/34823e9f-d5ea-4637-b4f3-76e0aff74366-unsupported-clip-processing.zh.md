# 素材已准备但片段仍需要缺失的处理能力

[English](34823e9f-d5ea-4637-b4f3-76e0aff74366-unsupported-clip-processing.md) | 中文

## 症状与复现

用户把原生音频范围收敛到基础操作。工程仍可含变调、拉伸和 Warp 数据。仅凭素材已准备无法判定某个实例能否处理。

## 原因与修复

保留锚点和源时间映射。预览跳过不支持的片段，只保留首条处理能力不足的诊断。要获取完整清单，请逐个查询 `clips.unsupported_processing`。另外检查 `media.prepared`，拒绝受影响的导出请求。不能因有普通插入效果器就推断具备相应能力。

## 验证与边界

元数据检查区分文件未加载和编辑不受支持。拒绝整批前核对可听范围与选轨。未验证解码、DSP、听感或实际导出。

核对位置 · [media.rs](../../engine/src/audio/media.rs) · [tests.rs](../../engine/src/session/media/tests.rs) · `3e32861` · `8a43373`

相关案例 · [乐器宿主崩溃后回退到内置音色](b1c39b3f-baeb-4ef0-a104-deec2488c0e9-instrument-fallback-after-crash.zh.md)
