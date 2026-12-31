# 快照标签校验导致非 Windows 平台无法构建引擎

[English](0a49b5de-aab2-4041-abcc-dd8d8a364008-portable-snapshot-tags.md) | 中文

## 症状与原因

在 Apple Silicon 上运行 `cargo build --locked -p velto-engine -p velto-ui --bins` 时，GUI 构建成功，引擎报错 `E0425`。[快照标签](../../engine/src/session/version_retention.rs)按斜杠拆分后，需要逐段检查 Windows 保留名。[名称校验函数](../../engine/src/session/backups.rs)只做字符串处理，但 `#[cfg(windows)]` 让其他平台在编译时排除了它。

## 修复与验证

所有目标平台都编译名称校验函数，Windows 路径处理仍按平台编译。如果其他系统跳过校验，就会接受 `release/Con.txt` 这类无法在 Windows 上保存为普通文件的标签。

两个程序均已在 `aarch64-apple-darwin` 上构建成功。[标签测试](../../engine/src/session/version_retention/tests.rs)确认创建和删除操作都会在访问 Git 前拒绝嵌套路径中的保留名，也在临时仓库中成功创建和删除了合法标签。未在 Windows 和 Linux 上运行。
