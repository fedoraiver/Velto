# 037 · 测试能编译，基准示例却无法分发命令

[English](037-benchmark-dispatch-visibility.md) | 中文

## 症状与复现

引入桌面私有通道后，基准示例仍调用仅测试构建可见的方法。只编译主程序发现不了示例错误。

## 原因与修复

示例在不同的编译上下文中引入引擎模块。改用正式连接分发入口，不传受信桌面身份。保留测试辅助方法的可见性限制。

## 验证与边界

集成时临时降低了本地引擎优化级别，`cargo check --workspace --all-targets --locked --offline -j 1` 通过。未执行基准或音频负载。

核对位置 · [benchmark.rs](../../engine/examples/benchmark.rs) · `1ca1e37`

相关案例 · [036](036-cargo-shared-intermediate-lock.zh.md)
