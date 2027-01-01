# 最新起音尚未进入缓冲时，找回可能选中旧乐句

[English](bdff8745-1209-43fb-b760-835de26438a5-retrospective-pending-input.md) | 中文

## 触发条件与原因

上一次轮询收到了输入口 A 的演奏。此时输入口 B 较晚发出的音符可能已在队列中。此时立即查看缓冲就会选中 A。各设备使用独立时钟，比较设备时间戳也无法解决。排空队列还会带来另一种风险。控制台按键可能在排空期间提交混音编辑，使请求中的修订号过期。

## 修复

核对源文本后，[找回逻辑](../../engine/src/session/retrospective.rs)在播放时刷新播放位置，并按统一截止时刻执行一轮[有界输入合并](../../engine/src/session/midi_ports/mod.rs)。控制台消息交给控制台处理。普通消息在路由或 MIDI 处理之前进入私有缓冲。合并入口在常规轮询和找回时都会检查控制台权限。找回逻辑再次核对所属连接、活动流、修订号和源文本，再选择乐句。只有事务提交成功后才记录新的片段身份。队列繁忙时可能还需一次轮询。

## 检查与限制

静查确认在第二次源文本核对后才选取输入流。macOS 集成验证通过了全部 12 项隔离检查，包括 2、5、9 秒停顿阈值下的乐句分段。复核时 Windows 结果待验。对于输入顺序，这些检查只覆盖已进入缓冲的数据。[双输入回归](../../engine/src/session/retrospective/ports.rs) `retrospective_authorized_fifo_only_no_learn_replay_or_injected_input` 将设备时间戳较小、实际到达较晚的音符留在队列里。此夹具需要 Windows 租约，本次排除执行。尚未在运行时验证带待处理输入的事务以及同时发生的控制台编辑。

另见[在首包前绑定端口](75a4225d-f919-4169-b17d-437f001348e1-retrospective-stream-owner.zh.md)和[停止录制时为何延后分派控制台命令](90b0ebbc-6041-4158-9e87-e5b6102578ae-console-stop-drain.zh.md)。
