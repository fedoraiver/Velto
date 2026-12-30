# 分开检查丢弃草稿和退出引擎

[English](d7b71ee9-8615-441b-81bc-331f3bf65aea-discard-workspace-blockers.md) | 中文

点击**仅丢弃我的草稿**后，关闭提示框只显示笼统的忙碌错误。[退出检查](../../engine/src/session/managed_desktop.rs)还会因空闲的 MIDI 连接和插件目录发现而阻止退出，这两项都不写草稿。录屏没有记录当时具体命中了哪个条件。

[丢弃操作](../../engine/src/session/drafts.rs)保留对活动任务的检查，并返回第一个具体原因。空闲端口和目录发现可以继续工作。退出和空闲回收的检查规则保持不变。共享工作区的关闭提示框使用 `only_mine`。执行时引擎会再次核对修订号、管理权限、其他连接、待提交修改的作者和保留的历史。

定向检查已通过，覆盖无法确认作者的外部修改和导出从进行中转为完成的情形。[导出用例](../../engine/src/session/managed_desktop.rs)补齐了任务结构要求的格式、位深和尾音长度，确保测试实际执行丢弃检查。

[内存端口测试](../../engine/src/session/midi_ports/tests.rs)区分空闲连接和已预留的音符。[模拟桌面测试](../../engine/src/session/drafts/tests/close.rs)覆盖丢弃受阻、重试、另一名编辑者加入以及断开连接后留下的修改。原代码隐藏了音符预留这一具体原因。未使用实际 MIDI 端口或播放。另见[关闭反馈](2fadb2fd-018e-4b19-97ee-21f03fc4ada3-close-feedback.zh.md)。
