# 排队启动时客户端提前超时

[English](cff84b18-7688-450c-bdaf-7ff6abf27654-manager-queue-deadline.md) | 中文

旧客户端的 30 秒限制可能在排队 25 秒后、引擎尚未启动完毕时到期。Mac 客户端现在为排队、回复、握手和额外开销共留出 105 秒。超时后结果未知，不自动重发。

[`manager.rs`](../../local/src/manager.rs) · [`manager.rs`](../../protocol/src/manager.rs) · [`manager.mjs`](../../tools/velto-js/manager.mjs)

初版相加仅为 101 秒，`checks_the_build_before_forwarding_and_never_retries_a_timeout` 失败。补回额外开销后通过。JavaScript 超时设置只核对了源码。未启动引擎或测量耗时。
