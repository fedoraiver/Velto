# 素材已准备但片段仍需要缺失的处理能力

[English](34823e9f-d5ea-4637-b4f3-76e0aff74366-unsupported-clip-processing.md) | 中文

## 症状与复现

用户要求原生音频处理只支持基础操作。工程仍可含变调、拉伸和 Warp 数据。仅凭素材已准备无法判定某个实例能否处理。

## 原因与修复

保留锚点和源时间映射。预览跳过不支持的片段，只保留首条处理能力不足的诊断。要获取完整清单，请逐个查询 `clips.unsupported_processing`。另外检查 `media.prepared`，拒绝受影响的导出请求。不能因有普通插入效果器就推断具备相应能力。

## 验证与边界

元数据检查区分文件未加载和编辑不受支持。拒绝整批前核对可听范围与选轨。未验证解码、DSP、听感或实际导出。

核对位置 · [media.rs](../../engine/src/audio/media.rs) · [tests.rs](../../engine/src/session/media/tests.rs) · `3e32861` · `8a43373`

相关案例 · [乐器宿主崩溃后回退到内置音色](b1c39b3f-baeb-4ef0-a104-deec2488c0e9-instrument-fallback-after-crash.zh.md)

## 原生片段处理的需求变化

原生处理器现已支持独立变调、保调拉伸和非线性 Warp。此前的拒绝行为符合当时的需求范围。即使素材离线，合法媒体片段实例现在也会返回 `unsupported_processing: []`。MIDI 仍返回 `null`。[查询与导出准入检查](../../engine/src/session/media/tests.rs)将处理能力和素材准备状态分开判断。[ARA 映射限制](../../protocol/src/media/ara.rs)仍适用于已绑定的片段，包括已旁通的片段。启用 ARA 后，如果没有匹配且已获授权的渲染器，仍不会回退到干声。

另见[音高与时间控制](../media-stretch.zh.md)和[压缩时遗漏孤立起音](72448d97-1f4c-4bbc-8ea1-0ce2316fb385-compressed-clip-attacks.zh.md)。
