# 受管桌面端失去权限后仍保持输入活动

[English](29ed4e50-96e8-4389-b850-81d45a68c189-managed-input-revocation.md) | 中文

## 症状与根因

另一名管理者收紧桌面端的权限后，后续命令无法通过权限检查，输入、监听和待处理的录音却可能继续。[参与者更新逻辑](../../engine/src/session/participants.rs)修改了授权和客户端上下文，未复核原连接正在进行的操作。恢复授权后，旧录音可能仍可保存。

## 修正

授权成功写入存储后，更新当前授权并[检查原输入所属连接](../../engine/src/session/devices.rs)。失去已验证的桌面绑定、全局范围或 `devices` 时，解除输入准备。设备权限仍有效而 `files` 或 `edit` 缺失时，取消录音订阅并丢弃录音，监听继续。重新核对参与者授权范围或移除参与者时也要复核归属。写入授权失败时，必须在修改运行状态前返回。另见[桌面端音频权限报告](5edb8127-c127-4145-ae89-df28cf225d9f-desktop-audio-permissions.zh.md)和[共享监听的归属](413a9fc4-b848-41e8-94bc-5db7b040f980-shared-monitor-ownership.zh.md)。

## 验证与边界

在 macOS arm64 上，[`managed_grant_changes_stop_only_the_original_owners_unauthorized_work`](../../engine/src/session/audio_recording/package_tests.rs) 使用临时授权存储和已写入的标记通过验证。覆盖了对最后一名具有管理权限的所有者降权被拒、同名的另一名管理者、降为查看者、撤销角色、收窄范围、逐项失去权限及重新授权。已丢弃的录音 ID 无法再用于发布。未使用账户存储、麦克风或运行中的桌面端。
