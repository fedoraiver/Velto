# VST3 重置时的释放事件可能挤满首包事件表

[English](5622bfa1-4e83-4540-9a8f-57d92faf7820-vst3-reset-capacity.md) | 中文

## 触发条件与根因

新计划复用启用了 MIDI 的设备时，首块的 `continuous == 0`。从 `2669c0f` 起，[VST3 桥接层](../../engine/src/plugins/host/native/bridge.cpp)会先为 `held[128]` 中每个仍在发音的条目发送一个 Note Off，再追加新块的音符事件。两个循环共用一张容量为 256 的 `EventList`。即使只剩一个旧音符，加上满载的新包也需要 257 个位置。`addEvent` 失败时，桥接层会在处理该块之前返回错误码 `8`。

## 为两个循环预留空间

提交 `6d693f2` 将本地事件表改为 `EventList events{256 + 128}`。桥接层可以先在偏移零处写入最多 128 个释放事件，保留原通道、键号和音符 ID，再追加最多 256 个传入事件。[Rust 数据包上限](../../engine/src/plugins/host/shared.rs)和[原生块布局](../../engine/src/plugins/host/native/bridge.h)仍允许 256 个音符事件。只有桥接层的事件表扩容。

## 静态核对与限制

对照两个循环的上界和事件表容量可知，最多需要 384 个位置。没有旧音符时仍只需最多 256 个位置。[`part_note_ids_preserve_channels_across_overlaps_releases_and_reuse`](../../engine/src/audio/graph/hosted.rs) 检查 Rust 侧释放事件的身份和顺序，未覆盖原生事件表。

此前 MSVC 编译已通过。本次仅核对源码，尚未在运行时验证重置时同时存在 128 个旧音符和 256 个传入事件的情况。没有证据表明 MODO BASS 现场触发了这一边界。另见[短音丢失](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.zh.md)和[前台输出流提前关闭](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.zh.md)。

## 为每个起音的表情预留空间

引入[逐音符表情](../note-expression.zh.md)后，一条输入记录可以产生一个音符事件以及调音、压力和亮度三个事件。此前的 384 条上限适用于旧事件格式。[桥接层](../../engine/src/plugins/host/native/bridge.cpp)现在预留 `4 * 256 + 128` 个位置。静态检查确认，计入最初的释放事件后，最多需要 1152 个位置。[MIDI 字节回归](../../engine/src/plugins/host/shared/mpe/tests.rs)已通过，覆盖 MIDI 路径先释放 128 个旧音符再接收 256 条记录的情况。该测试无法验证原生 VST3 事件交付。本次检查未编译或运行当前桥接库。

另见[密集音符事件分包](9e804524-7378-443d-b50f-3c91b35c9636-dense-note-packets.zh.md)和[拒绝旧版布局](2e217b91-7944-4692-ad78-c560963d9055-note-layout-version.zh.md)。
