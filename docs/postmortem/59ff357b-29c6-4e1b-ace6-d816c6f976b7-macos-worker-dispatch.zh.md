# 工作进程参数误入工程启动流程

[English](59ff357b-29c6-4e1b-ace6-d816c6f976b7-macos-worker-dispatch.md) | 中文

Mac 工作进程已经编译，但程序只在 Windows 上识别探测和宿主参数。macOS arm64 现在也接受独立传入的任一参数，在取走管理器令牌后、查找设置前分派，并保留父进程检查。

[`main.rs`](../../engine/src/main.rs) · [`macos_workers.rs`](../../engine/tests/macos_workers.rs)

`macos_worker_modes_require_a_parent_before_reading_a_request` 在空环境中调用两个正式入口，均因缺少所有者而拒绝。未扫描或启动插件。
