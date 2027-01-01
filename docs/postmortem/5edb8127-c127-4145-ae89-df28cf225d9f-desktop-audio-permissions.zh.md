# 桌面端快照高估了录音权限

[English](5edb8127-c127-4145-ae89-df28cf225d9f-desktop-audio-permissions.md) | 中文

## 症状与根因

当受管桌面端的 `devices` 仅限部分音轨，或缺少 `files` 或 `edit` 时，快照可能显示两项音频权限都已启用，但引擎会拒绝相应操作。[连接请求分派逻辑](../../engine/src/session.rs)只检查了一项能力，就设置了两个返回标志，遗漏了授权范围。

## 修正

分派结束清除临时身份后，显式传入已验证的连接 ID。在状态和传输快照中，按[本地授权规则](../../engine/src/session/participants/local.rs)分别计算 `input_allowed` 和 `recording_allowed`。直接会话中已验证的桌面端保留原有权限。返回值不会改变会话授权。[撤权时终止活动输入和录音](29ed4e50-96e8-4389-b850-81d45a68c189-managed-input-revocation.zh.md)是独立的权限执行步骤。

## 验证与边界

[`desktop_snapshots_distinguish_global_input_and_recording_access`](../../engine/src/session/managed.rs) 在 macOS arm64 上通过。该测试使用合成桌面回复和临时授权，对比 `sync`、`get_context` 和 `audio_recording` 的状态。[直接会话桌面端与私有输入检查](../../engine/src/session/devices/tests.rs)也已通过。尚未验证可见控件和实际桌面连接。
