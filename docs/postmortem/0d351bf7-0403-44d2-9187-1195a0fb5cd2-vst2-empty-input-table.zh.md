# 零输入 VST2 乐器收到空指针表

[English](0d351bf7-0403-44d2-9187-1195a0fb5cd2-vst2-empty-input-table.md) | 中文

## 症状与根因

零输入乐器仍可能利用传入的指针构造长度为零的切片。空指针不符合切片构造函数对地址对齐和非空的要求。

## 修正

最初的修复即使在零输入时也传入栈上的表。改用可变引脚数后，[VST2 处理器](../../engine/src/plugins/host/vst2/process.rs)对 [`Pins::pointers`](../../engine/src/plugins/host/vst2/pins.rs) 准备的输入、输出切片调用 `as_mut_ptr()` 并传入返回值。空输入切片提供已对齐的非空地址，表项数为零。声明的输入数保持为零，不能解引用该地址。处理器在整个调用期间持有两张表，每个处理区间都重填表项，无需重新分配。

## 回归与边界

原有源码与构建检查未运行处理器。静查新调用点确认，零输入与其他布局走同一路径。`vst2_split_pointer_indices_cover_only_declared_planes` 检查各区间的地址、对齐、表长和偏移。`vst2_zero_input_instrument_uses_only_selected_return_slots` 覆盖非连续的辅助返回。在 `b18e3b20` 上，Windows x64 构建和这两项测试均通过。两项测试都未调用厂商插件的处理函数。

另见 [VST2 布局声明和故障恢复](2efaac68-6c22-4f17-b527-6b6a7f52faff-vst2-layout-identity.zh.md)。
