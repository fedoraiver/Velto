# 锁定构建缺少 macOS 直接依赖

[English](e7b44f4e-9f8a-4fa3-909a-bce9a807453d-macos-workspace-dependencies.md) | 中文

把管理器、私有存储和工作进程分支合并后，锁文件中的依赖关系仍不完整。其他包已经使用的库，引擎仍不能直接引用。按目标平台声明直接依赖，保留 Windows 特性，同时锁定管理器的 rustix 和 tempfile、协议的 cc 和本地库，以及引擎的 libc、Objective-C、CoreMIDI 和 cc 依赖。

[`Cargo.toml`](../../engine/Cargo.toml) · [`Cargo.toml`](../../manager/Cargo.toml) · [`Cargo.toml`](../../protocol/Cargo.toml) · [`Cargo.lock`](../../Cargo.lock)

Apple 芯片平台上 `cargo build --workspace --offline --locked` 通过。Windows 仍需单独构建。
