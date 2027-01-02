# 为已核实的插件产品选择一种格式

[English](c06b73b6-f083-46aa-ad09-7a40b8d1d069-plugin-format-priority.md) | 中文

## 需求变更

选择器原先让用户在每个产品行上另选格式。截图中 Ample Guitar SC 还有两行，显示名一致。仅凭名称无法判断两个类 ID 是否属于同一产品。

新需求还要求在添加或替换插件时隐藏所选格式。[浏览器](../../ui/src/panels/plugin_browser.rs)、[插槽和检查器选择器](../../ui/src/plugins/placement/picker.rs)及[模块网络](../../ui/src/panels/mixer/network/catalog.rs)现在共用产品标签。同名且有歧义时显示厂商和类 ID。[离线占位设备](../../ui/src/plugins/devices.rs)展开后才显示格式选项。设置和已放置设备保留具体格式信息。

## 产品身份与焦点

[产品分组](../../ui/src/plugins/placement/products.rs)保留完整的 VST2 替换 UID、厂商、名称和角色校验。身份有歧义时需要显式分组。设置页保留各格式的诊断并保存优先顺序。新选择使用合格候选中优先级最高的格式。搜索可以命中同组其他版本。拖动保留原指纹，候选失效则拒绝放置。

集成时发现，点击结果后，搜索框可能在第二次按下鼠标前失去焦点。[鼠标分派](../../ui/src/mouse.rs)现在单独识别目录搜索框，使双击能正常完成，同时保留其他文本输入框的行为。

## 采用独立类 ID 的产品重复显示

Windows 插件目录中，Arturia 的 Analog Lab V 在两种格式下均为乐器。VST2 类 ID 为 `416C6176`，VST3 类 ID 为 `4172747541564953416C617650726F63`。旧的自动规则要求完整替换 UID 以 `565354` 开头，因此没有手动关联时，这两个模块会分开显示。旧规则也无法自动匹配 CLAP。

仅在选择新设备时，先在完整目录中比对厂商、完整产品名、已知用途和不含扩展名的模块文件名，再筛选结果。每种格式只能有一个候选，且类 ID 必须有效、唯一。保留手动关联，遇到替换 ID 冲突时不推断分组。显示分组与已核实的替换建议分开处理。仅当浏览器确实会选中已核实的候选时，才提示**可在浏览器中另选**。查找已有实例时始终按原始标识核对。

## 模块文件名不同

Windows 目录中，五组文件名不同的产品里，Ample Ethno U、Ample Guitar M、ValhallaFreqEcho 和 ValhallaSpaceModulator 均已匹配完整替换 UID。Ample Guitar SC 的文件名为 `AGSC.vst3` 和 `Ample Guitar SC.dll`。其 VST3 类 ID `ABCDEF019182FAEB4170736441677363` 在固定标记和非零的四字节厂商代码之后嵌入了 VST2 代码 `41677363`。当元数据一致且只有一对候选时，选择器接受这种结构。仅凭相同尾码、缩写或架构标记无法关联处理器。嵌入的代码有冲突时，即使文件主名一致也不推断分组。

## 检查器请求时机

macOS 上的 `7174a281` 编译通过，但[检查器放置测试](../../ui/src/plugins/placement/tests.rs)预期展开**插件设备**时才发出请求。第 0 插槽有 CLAP 效果器时，折叠的[检查器](../../ui/src/plugins/devices.rs)已经为声部摘要排入了 `list_plugin_devices` 请求。测试现在通过 `take_status_request` 取出该请求，核对下一空闲帧没有重复请求，回填响应后再展开面板，确认未重发请求。[模块网络选择器的帧释放失败](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.zh.md)另有原因。

## 验证

原有模拟测试均通过，覆盖六种顺序、重置、替换 UID、手动关联、搜索和放置。当时未取得 Ample 截图中的实际类 ID。

更新后的[产品测试](../../ui/src/plugins/placement/products/tests.rs)使用目录报告的类 ID 和模拟指纹，覆盖身份冲突。只读比对这五组目录条目，确认四组匹配完整替换 UID，一组匹配嵌入的代码。[浏览器](../../ui/src/panels/plugin_browser/tests.rs)、[放置](../../ui/src/plugins/placement/tests.rs)和[模块网络](../../ui/src/panels/mixer/network/tests.rs)测试检查可见标签及选中的格式、类和指纹。代码格式和界面路径检查通过。

在 `d74074f9` 上，Windows 的 45 项和 macOS 的 44 项定向测试全部通过。两端均运行了修正后的 `network_picker_shows_one_product_and_pins_the_first_scanned_format` 和 `inspector_catalog_uses_slot_rules_and_reviews_unknown_roles_and_replacements` 测试。

在 Windows 桌面端实测 `4aa20df3` 时，**浏览器 → 插件**中的以下搜索结果均未显示格式标签。

| 搜索词 | 行数 | 产品 |
| --- | --- | --- |
| `Analog` | 1 | Analog Lab V |
| `AGSC` | 1 | Ample Guitar SC |
| `Ample` | 3 | Ample Ethno U、Ample Guitar M、Ample Guitar SC 各一行 |

Windows 实测未更改用户偏好。尚未在真机上逐一切换全部六种格式优先顺序，也未在 macOS 桌面端实测选择器。
