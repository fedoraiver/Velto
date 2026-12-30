# 跟随选区时暴露其他参与者的窗口信息

[English](fe41c10f-83b4-4f55-afdb-466a81439725-following-private-windows.md) | 中文

## 症状与原因

客户端可以在窗口描述中写入私有信息。跟随者通过上下文接口能读到原始内容，间接跟随也存在相同问题。仅过滤工程快照会漏掉这条路径。

## 修正

[客户端上下文](../../engine/src/session/client_context.rs)将跨身份的选区共享限制在已发布文档中存在的标识上。只有同一认证身份才能获得窗口详情。私有轨道不会因跟随而暴露。

## 验证与限制

`following_another_actor_shares_only_published_ids_and_never_window_payloads` 已通过。测试用模拟连接、唯一标记和私有轨道检查直接与链式跟随，未启动真实桌面端。
