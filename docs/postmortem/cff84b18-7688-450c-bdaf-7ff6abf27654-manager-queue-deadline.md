# The client gives up during a queued launch

English | [中文](cff84b18-7688-450c-bdaf-7ff6abf27654-manager-queue-deadline.zh.md)

The old 30-second client limit could expire after 25 seconds of queuing and before engine startup completed. The Mac client now allows 105 seconds for the queue, reply, handshakes and overhead. A timeout leaves the outcome unknown. Never retry automatically.

[`manager.rs`](../../local/src/manager.rs) · [`manager.rs`](../../protocol/src/manager.rs) · [`manager.mjs`](../../tools/velto-js/manager.mjs)

The initial 101-second sum failed `checks_the_build_before_forwarding_and_never_retries_a_timeout`. Restoring the overhead made it pass. We checked the JavaScript timeout in source only. We did not launch an engine or measure elapsed time.
