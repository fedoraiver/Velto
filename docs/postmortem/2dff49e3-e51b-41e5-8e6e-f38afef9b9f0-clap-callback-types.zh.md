# 大小检查未能发现 CLAP 回调类型差异

[English](2dff49e3-e51b-41e5-8e6e-f38afef9b9f0-clap-callback-types.md) | 中文

## 触发条件和原因

本次新增需求是从 CLAP 官方头文件生成 Rust 绑定。将 `02a28722` 的声明与[工厂](../../tools/clap/include/clap/factory/plugin-factory.h)、[流](../../tools/clap/include/clap/stream.h)和[图形界面](../../tools/clap/include/clap/ext/gui.h)的定义对照时，另行发现了类型错误。本次检查未观察到运行时故障。

扫描器和测试夹具各自定义了工厂。扫描器用不透明指针代替带类型的宿主和插件指针。工作进程把流回调中的 C `void` 指针写成了字节指针，还省略了多个图形界面回调的具体签名。部分扩展表把函数指针表示成必须非空的 Rust 函数，回调缺失时，工作进程还来不及拒绝调用就可能已经构造了无效的 Rust 引用。这些差异都不会改变函数表的大小。

## 修正和验证

[共享绑定](../../engine/src/plugins/clap_ffi/mod.rs)保留了指针类型，允许回调为空。[工作进程](../../engine/src/plugins/host/clap/mod.rs)在调用前检查所需的回调。[状态适配代码](../../engine/src/plugins/host/clap/state.rs)只在有长度限制的复制操作中把流缓冲区转换为字节指针。[升级 CLAP](../clap-bindings.zh.md) 时，应同时保留[回调类型检查](../../tools/clap/check.rs)和自动生成的布局断言。

使用固定版本的头文件生成绑定时，除枚举的符号差异外，Windows x64 和 macOS arm64 的结果一致。在 Windows 的临时副本里重新生成，结果逐字节一致。校验程序分别拒绝了修改过的头文件和过期的绑定。分别修改结构体布局和 `reset` 的调用约定后，元数据编译分别报出 `E0080` 和 `E0308`。本次静态核验未覆盖产品构建、macOS 原生编译或运行时行为。

在 `0a72cebb` 上，Windows x64 和 macOS arm64 都编译了集成测试。除 CLAP 空闲复位测试外，两端各通过 29 项 CLAP 检查，覆盖端口元数据、音符和表情消息、编辑器复用、产品身份和备用控制界面。macOS 生产构建的依赖清单包含生成的声明和 Cocoa 适配层。这些检查只在内存中运行，未加载厂商插件、打开原生编辑器或播放音频。
