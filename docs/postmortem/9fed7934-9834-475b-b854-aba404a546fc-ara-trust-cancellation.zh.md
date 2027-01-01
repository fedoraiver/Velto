# 已放弃的 ARA 启动可能留下记忆授权

[English](9fed7934-9834-475b-b854-aba404a546fc-ara-trust-cancellation.md) | 中文

## 触发条件与症状

启动任务可能在发现取消前保存待提交的决定。即使会话从未接受这次启动，下次匹配的请求也可能跳过确认。

## 原因和修复

[许可](../../engine/src/plugins/trust.rs)在提交启动时核对锁定文件并持有撤销锁。[ARA 状态机](../../engine/src/session/ara/open.rs)随启动结果返回尚未发布的许可。只有所属会话在重新核对片段、代次、所有者和源码后才能提交。丢弃已放弃的结果也会丢弃对应选择。

## 验证与边界

[合成存储测试](../../engine/src/plugins/trust/tests.rs)模拟取消和丢弃迟到回包，随后要求重新决定。测试不会更改用户的信任记录，也不使用厂商模块。[桌面批准规则](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.zh.md)属于独立需求。

[控制层回归](../../engine/src/session/ara/open.rs)用两个同步通道把成功回包挡在关闭操作之后。错误片段和非关闭操作不触发取消。匹配的关闭操作让任务进入排空状态，迟到结果被丢弃。测试用片段标识和空值代替媒体源与工作进程。

许可层检查和 `plugin_trust_ara_close_discards_a_successful_launch_before_commit` 均通过。关闭后临时名单为空，下次请求重新询问。
