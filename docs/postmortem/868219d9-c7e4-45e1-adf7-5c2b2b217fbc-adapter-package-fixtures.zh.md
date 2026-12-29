# 适配器测试依赖全新检出时不存在的文件

[English](868219d9-c7e4-45e1-adf7-5c2b2b217fbc-adapter-package-fixtures.md) | 中文

## 现象与原因

[离线参数测试夹具](../../engine/src/session/plugin_history/parameters/tests.rs)从适配器目录复制 `Offline.velto`，但仓库只提供工程包，因此测试可能在第一条参数断言之前就失败。[控件](../../engine/src/session/plugin_history/parameters/runtime/tests.rs)和[编辑器](../../engine/src/session/plugin_history/parameters/runtime/tests/editor.rs)夹具也用散文件拼装测试工程。示例旁边另存的状态文件可能与用户打开的包内数据不同。

## 修复与预防

[工程包辅助函数](../../engine/src/package.rs)将每个受版本控制的示例解包到空的临时目录。夹具在会话期间保留该目录，打开其中的 `project.velto`，同时使用旁边解出的状态文件。适配器清单仍作为单独的输入参与授权。不要用开发者本机的工作目录补齐测试缺少的文件。

将三个示例移到各自的清单旁是目录整理需求。测试夹具缺少文件是独立的缺陷。移除四份重复的状态文件之前，我们逐字节核对了每份文件和对应的包内成员。

## 验证

删除散文件后，[工程包测试](../../engine/src/package/tests.rs)中的 `adapter_packages_unpack_with_their_referenced_state_blobs` 和 `bundled_examples_round_trip_with_exact_bytes_and_resource_indices` 均通过。离线参数、模拟控件和编辑器测试也已通过。[示例校验](../../tools/example_packages.py)会核对源码摘要、成员清单和每个引用的状态文件的大小及 SHA-256 摘要。这些检查没有加载原生插件或使用音频硬件。
