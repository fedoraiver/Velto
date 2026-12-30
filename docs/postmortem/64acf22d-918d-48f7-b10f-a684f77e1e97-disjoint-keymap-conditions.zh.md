# 互斥的快捷键被误报为冲突

[English](64acf22d-918d-48f7-b10f-a684f77e1e97-disjoint-keymap-conditions.md) | 中文

## 症状与复现

预览未经本地修改的 [FL Studio 键盘预设](../../assets/keymaps/fl_studio.json)，会看到五对不可能同时生效的绑定。Ctrl+M 的作用取决于钢琴卷帘是否有焦点。Delete 在钢琴卷帘、编曲和曲线面板中各有一条命令，两两组合得到三对。Ctrl+A 在钢琴卷帘和曲线面板中也各有一条命令。

## 原因与修复

[预览逻辑](../../protocol/src/keyboard/presets.rs)发现按键相同或多步快捷键存在前缀关系时，直接标注冲突原因，没有检查两个条件能否同时成立。[桌面端](../../ui/src/actions.rs)从同一个 `panel` 值推导出 `pianoRollFocus` 和 `arrangementFocus`。不同面板可以同时保留选区。

复用[分派时的解析器](../../protocol/src/conditions.rs)读取带类型的比较和布尔运算。[重叠检查](../../protocol/src/conditions/overlap.rs)把这两个焦点标志转换为面板比较，只有所有分支组合都存在矛盾时才排除该对绑定。解析失败、展开超过 32 个分支或单个分支超过 32 项约束时，预览仍保留警告。预览分析不会改动实际生效的绑定。

## 验证与边界

隔离模拟为每对绑定检查了 640 种上下文。五对误报全部消失，每条绑定仍可单独生效。另将生成的 32,640 对条件与真值表比对，未发现误排的重叠条件。[预设测试](../../protocol/src/keyboard/presets/tests.rs)覆盖焦点、改绑、清空、多步快捷键前缀和冲突原因。[条件测试](../../protocol/src/conditions/overlap.rs)覆盖取反、比较和分析上限。联编后，共用检测器、公共键位预览和按焦点分派快捷键的 Rust 测试均已通过。未使用原生桌面输入。

相关案例 · [切换预设后演奏层丢失或残留旧命令](d0be486e-cdd5-4d39-849c-9972fb9989e4-masked-performance-layer.zh.md) · [重启后已清空的快捷键又出现](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.zh.md)
