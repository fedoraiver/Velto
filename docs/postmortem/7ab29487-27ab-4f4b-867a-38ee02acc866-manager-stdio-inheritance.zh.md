# 管理命令已回包，调用方却超时

[English](7ab29487-27ab-4f4b-867a-38ee02acc866-manager-stdio-inheritance.md) | 中文

## 症状与根因

Windows 冷启动时，`--manage` 只用 0.14 秒就返回 JSON。其他请求让管理器继续运行，读到 EOF 才返回的调用方等了近 46 秒。即使将标准流重定向到空设备并设置 `CREATE_NO_WINDOW`，子进程仍继承了多余的管道句柄。用休眠三秒的子进程即可独立复现。

## 修正

创建子进程前，`engine/src/manager.rs` 的 `isolate_standard_pipes` 取消标准管道句柄的继承，当前请求仍可使用这些句柄。管理客户端和受管引擎的启动通道都要处理。见 `ac8c6d4`。

## 回归与边界

在当前 Windows 用户没有活动 Velto 管理器时运行 `python -B tools/managed_session_tests.py -v`。管道名包含用户 SID，其他构建也可能已占用它。自动回归将整次 `list_sessions` 调用限于 15 秒，短于 30 秒空闲超时。另用 Windows 冷启动探针计时，修正后约 0.19 秒即可读到 JSON 行和 EOF。此前近 46 秒的等待包含其他请求延长管理器存活的时间。两组耗时均为单次记录。只测已有管理器无法发现此缺陷。
