# 冻结测试任务需要显式指定离线模式

[English](7682b01c-1684-47be-bf67-a8c7efc51f6c-offline-freeze-job-fixture.md) | 中文

## 触发条件与根因

将[宿主冻结测试](../../engine/src/exports/freeze_tests.rs)与实时导出一起编译时，Rust 在 `terminal_fixture` 报错 `E0063`。该夹具直接构造[导出任务](../../protocol/src/lib.rs)，以便在不启动工作线程的情况下检查发布流程。它漏填了新增的 `realtime` 和 `realtime_input` 字段。

## 修正

将 `realtime` 设为 `false`，将 `realtime_input` 设为 `None`，与[片段合并任务的请求](../../engine/src/exports/consolidate.rs)一致。冻结时可以单独请求插件宿主，这一选择不会指定设备或实时输入。

## 验证与限制

引擎、界面和协议三个包在 macOS arm64 上通过了锁定依赖的离线测试编译。`hosted_freeze_terminal_metadata_round_trips_enabled_devices_and_reopens` 和 `hosted_freeze_terminal_metadata_rejects_revocation_and_rolls_back_conflicts` 两项测试使用临时工程包和不透明字节，均已通过。测试没有使用设备、插件、解码器或导出工作线程。

## 冻结与批量响度调整一起集成时的检查

检查源码时发现同一夹具还需填写一个字段。将 `loudness` 设为 `None`，与[写入器对冻结和片段合并禁用响度调整的规则](../../engine/src/audio/wav.rs)一致。组合后的离线测试编译和上述两项终态元数据测试均在 macOS arm64 上通过。此次检查仅覆盖任务描述，未执行[实时响度处理路径](c3c32edc-d293-4258-a590-ffb541316397-realtime-export-loudness.zh.md)。
