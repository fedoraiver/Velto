# 自动备份让空闲引擎无法退出

[English](5a2e6d4f-648b-4832-9057-e36beea4007c-backup-resets-idle.md) | 中文

## 症状与根因

默认备份间隔和空闲期限都是五分钟。备份会在退出检查前启动并重置计时器，即使稍后发现内容没变。

## 修正

[分离空闲计时](../../engine/src/session/managed_desktop.rs)与最终忙碌检查。仅有备份时推迟退出，保留已累计的空闲时间。手动关闭、休眠和活动工作仍受保护。

## 回归与边界

`automatic_backup_blocks_exit_and_sleep_without_resetting_idle_time` 使用临时工程检查判定条件。未按实际时钟等待一个完整空闲周期。
