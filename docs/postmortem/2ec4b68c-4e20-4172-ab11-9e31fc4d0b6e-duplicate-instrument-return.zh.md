# 共享乐器返回与已有发送重复

[English](2ec4b68c-4e20-4172-ab11-9e31fc4d0b6e-duplicate-instrument-return.md) | 中文

## 症状与复现

用户发送可能和自动管理的声部返回使用相同输出与目的轨。删除或重复叠加都会改变用户的路由。

## 原因与修复

发布前把整张声部映射与已有发送比对。拒绝冲突，保留无关路由和侧链。MIDI 通道选择独立于输出总线选择。

## 验证与边界

`instrument_parts_never_claim_or_double_existing_sends` 检查冲突。支持[按需接线](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.zh.md)后，输出 17 是有效的工程编号。[CLI 和 MCP 检查](../../tools/instrument_parts_tests.py)保留输出 16，拒绝输出 0 和 MIDI 通道 17。外层包装器仍须实际提供请求的总线。本次更新只核对了测试源码，真实 FL Studio 兼容性和声音路由仍待验证。

核对位置 · [tests.rs](../../engine/src/session/plugin_history/tests.rs) · `8a4304f` · `7b266ff`

相关案例 · [首位插入乐器后运行中的效果器组被撤下](e88da53d-e49d-468f-b0ba-9fbc063484aa-effect-group-shift.zh.md)
