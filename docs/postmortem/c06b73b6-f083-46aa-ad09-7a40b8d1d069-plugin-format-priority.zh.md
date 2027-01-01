# 为已核实的插件产品选择一种格式

[English](c06b73b6-f083-46aa-ad09-7a40b8d1d069-plugin-format-priority.md) | 中文

## 需求变更

选择器原先让用户在每个产品行上另选格式。截图中 Ample Guitar SC 还有两行，显示名一致。仅凭名称无法判断两个类 ID 是否属于同一产品。

## 产品身份与焦点

[产品分组](../../ui/src/plugins/placement/products.rs)保留完整的 VST2 替换 UID、厂商、名称和角色校验。身份有歧义时需要显式分组。设置页保留各格式的诊断并保存优先顺序。新选择使用合格候选中优先级最高的格式。搜索可以命中同组其他版本。拖动保留原指纹，候选失效则拒绝放置。

集成时发现，点击结果后，搜索框可能在第二次按下鼠标前失去焦点。[鼠标分派](../../ui/src/mouse.rs)现在单独识别目录搜索框，使双击能正常完成，同时保留其他文本输入框的行为。

## 验证

`plugin_format_order_input_` 用例覆盖六种顺序和重置。`verified_pairs_have_one_row_and_unverified_names_require_explicit_links` 检查自动与显式分组。浏览器和放置用例覆盖搜索、回退和实际发出的选择。这些模拟均通过。未核实截图中的真实目录与类 ID，未扫描或加载插件。
