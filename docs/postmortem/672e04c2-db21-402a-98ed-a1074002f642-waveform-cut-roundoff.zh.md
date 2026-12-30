# 片段边界的舍入误差导致整页峰值被拒绝

[English](672e04c2-db21-402a-98ed-a1074002f642-waveform-cut-roundoff.md) | 中文

## 症状与根因

请求整个片段的波形可能失败，滚动到片段内部却能成功。十进制边界值 `0.3` 可能略早于计算所得的起点 `0.1 + 0.2`。[分页校验](../../protocol/src/media/peaks.rs)先严格比较边界，导致[片段时间换算](../../engine/src/session/time_map.rs)没有机会判定两者为同一拍。

## 修正

在校验[峰值请求](../../engine/src/session/media/peaks.rs)前，仅当 [BeatRange::same_beat](../../protocol/src/lib.rs) 判定为同一拍时，才将向外舍入的边界校正到准确切点。响应返回校正后的边界。负起点、真正越界和空区间仍会被拒绝。

## 验证与边界

隔离的区间逻辑检查在修复前拒绝了上述十进制起点。修复后，两端的舍入误差都能被接受，返回完整的 32 列请求范围，任一端超出容差仍会被拒绝。对应回归测试为 `waveform_edges_accept_decimal_roundoff_but_reject_crossing_a_cut`。检查未使用音频数据或网络传输，用户原片段的实际坐标仍未知。

另见[编排中的音频片段显示为空白](4af5fb3e-32d3-460e-9a7c-8d2fdd714b99-blank-clip-waveforms.zh.md)。
