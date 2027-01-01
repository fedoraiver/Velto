# 两个 Mac 引擎可能同时占用实时设备

[English](961487d4-ee8d-46d1-afba-95a149930a03-macos-realtime-owner.md) | 中文

通用占用逻辑总是返回成功，多个会话都可能成为活动所有者。现在在核验过的账户目录内获取非阻塞排他文件锁，复查文件与目录，并在持有期间保留锁。查询状态时不创建缺失的文件。

[`realtime.rs`](../../engine/src/session/realtime.rs) · [`macos.rs`](../../local/src/user_data/macos.rs) · [`tests.rs`](../../local/src/user_data/tests.rs)

`realtime_lease_is_nonblocking_private_and_does_not_create_on_status` 在临时主目录通过。未访问实际账户目录和设备。
