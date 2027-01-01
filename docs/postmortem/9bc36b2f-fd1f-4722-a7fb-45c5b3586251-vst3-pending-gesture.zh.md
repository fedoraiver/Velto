# VST3 手势读取失败后编辑器停止响应

[English](9bc36b2f-fd1f-4722-a7fb-45c5b3586251-vst3-pending-gesture.md) | 中文

## 症状与原因

一次 VST3 编辑结束后，[编辑器消息处理](../../engine/src/plugins/host/native/editor.cpp)会暂停，等待桥读取参数的最终值。[原生桥](../../engine/src/plugins/host/native/bridge.cpp)过去只在成功时清除待处理标记。若状态捕获失败但工作进程仍正常，轮询可能反复读取同一个手势，手动保存可能持续受阻，同一线程上的其他编辑器也可能停止响应。Rust 测试夹具在失败时已经会消费通知。

## 修正

校验期间保留待处理标记。读取已上报的手势时，无论成功还是失败，都[只消费一次通知](../../engine/src/plugins/host/native/capture.h)。只有推迟读取时才保留待处理标记。手动捕获和旧状态检查不会消费其他通知。读取失败后，工作进程仍会复查运行状况并保留上次确认的检查点。

## 验证与边界

Windows x64 上启用和未启用 ARA 的两种桥均编译通过。[模拟编辑器测试](../../engine/src/plugins/host/native/editor_test.cpp)在两种配置下都通过，覆盖两个待处理的编辑、推迟读取、读取失败、手动重试和最终待处理计数。测试直接调用共用的捕获逻辑，未加载厂商模块或打开真实窗口。厂商回调及窗口响应情况仍待验证。

相关案例 · [防止失败的捕获进入工程历史](d9363b62-98b7-4234-995e-423366eb4a5d-plugin-capture-publication.zh.md)
