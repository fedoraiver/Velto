# 重复保存相同插件状态时漏检快照损坏

[English](9183e76e-5cd8-44d6-bc15-1adf073ee6c9-unchanged-plugin-snapshot.md) | 中文

## 症状与原因

保持运行中的音色不变，把已保存的组件文件改成相同长度的错误内容，或移走控制器数据。第一种情况下手动保存报告成功，第二种情况下启用自动保存的编辑器直接关闭。两条路径都核对了工程文本，却跳过了引用变化时才执行的资源校验。

## 修正

报告重复保存成功前，[检查现有快照](../../engine/src/session/plugin_history.rs)并复核工程文本。工作进程报告状态未变时，[自动检查](../../engine/src/session/plugin_host.rs)也执行这一步。[资源存储](../../engine/src/plugin_state/resources.rs)会核对长度和摘要。检查报错时，正常运行的插件组仍然可用，损坏的文件保持原样。恢复原始数据后可以重试。

## 验证与边界

Windows x64 上的无声工作进程复现了这两种情况。修正后两项回归测试均通过。[手动保存测试](../../engine/src/session/plugin_host/state_tests.rs)检查修复后的重做操作。[关闭测试](../../engine/src/session/plugin_host/auto_save_tests.rs)检查重试成功前的错误提示、窗口状态和授权。这些测试使用临时文件，未覆盖校验结束后文件再次变化的情况。

相关案例 · [工程写入成功后确认捕获](d9363b62-98b7-4234-995e-423366eb4a5d-plugin-capture-publication.zh.md)
