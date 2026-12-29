# 清理临时工程包时报 Windows 错误 32

[English](b2cf72d8-d789-427c-9890-9489aac8ca06-workspace-close-race.md) | 中文

## 症状与根因

关闭请求成功后，发现列表不再显示引擎。测试立即移除临时工程包目录树，此时正在退出的进程仍持有工作区目录。

## 修正

在 `tools/managed_session_tests.py` 中核对会话 ID 和工程路径，发出关闭请求前取得进程同步句柄，再等待该进程退出。设置等待上限，始终释放句柄。见 `ac8c6d4`。

## 回归与边界

修改后 `test_portable_copy_opens_under_its_outer_identity` 在临时工程上通过。验证范围为无界面正常退出，未覆盖强制退出或开着的桌面窗口。
