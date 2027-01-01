# 独立引擎缺少麦克风用途说明

[English](274d2339-de75-4a37-af5d-01780f91a252-microphone-purpose.md) | 中文

权限检查读取请求进程的主包。仅为应用设置说明时，直接启动的引擎仍缺少用途信息。现在将用途说明嵌入引擎的 Mach-O 映像，应用也提供英文和简体中文文案。授权结束只清除等待状态，不会自动启用输入。

[`Info.plist`](../../engine/macos/Info.plist) · [`microphone.rs`](../../engine/src/audio/capture/microphone.rs) · [`package_macos.py`](../../tools/package_macos.py)

`coreaudio_never_prompts_for_restricted_denied_unknown_or_missing_purpose` 和本地应用包的 `--verify` 已通过。未测系统弹窗和实际录音。
