# A worker mode falls through to project startup

English | [中文](59ff357b-29c6-4e1b-ace6-d816c6f976b7-macos-worker-dispatch.zh.md)

The Mac worker compiled, but the binary only recognized probe and host flags on Windows. Accept each flag as the sole argument on macOS arm64 after consuming the Manager token and before looking up settings. Keep the worker’s parent check.

[`main.rs`](../../engine/src/main.rs) · [`macos_workers.rs`](../../engine/tests/macos_workers.rs)

`macos_worker_modes_require_a_parent_before_reading_a_request` invoked both production modes with an empty environment. Both rejected the missing owner. No scan or plug-in launch was attempted.
