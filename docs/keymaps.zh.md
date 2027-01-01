# 键盘和鼠标预设 API

[English](keymaps.md) | 中文

键盘和鼠标可以共用一套预设，也可以分别选择不同的预设。引擎将生效的绑定保存在 `desktop.keys` 和 `desktop.mouse_bindings` 中。桌面端根据这些绑定分派命令并显示提示。引擎将两项选择、预设库和每套预设的本地修改保存在 `desktop.keymaps` 中。切换预设会保留[命名层](keyboard.zh.md)和扩展偏好，不影响工程版本或撤销历史。

Velto 默认布局和八套内置预设都将 `escape` 绑定到 `velto.close_last_floating_window`。只有此动作允许单独使用 Esc。即使改绑或清空该绑定，Esc 仍可取消按键序列，或重置演奏层并释放该层的音符。

## 选择和编辑桌面预设

打开**设置 → 键盘与鼠标**，查看键盘和鼠标各自生效的预设。预览 Velto 或其他 DAW 的布局，核对新增、移除和可能冲突的绑定后再应用。可以一起切换键鼠，也可以只切换键盘或鼠标。要保留当前快捷键并尝试不同的钢琴卷帘手势，只切换鼠标即可。同一个键或手势可在不同的 `when` 条件下执行不同命令。

- [FL Studio、Cubase 和 Ableton Live](keymaps/k02.zh.md) 包含按场景切换和切分的命令。
- [REAPER、Studio One 和 Pro Tools](keymaps/k03.zh.md) 使用 Windows 布局。
- [Logic Pro 和 Bitwig Studio](keymaps/k04.zh.md) 包含 Logic Pro Mac 键位的 Windows 适配版。

要使用 FL Studio 的鼠标手势，可以将 **FL Studio** 同时应用到键盘和鼠标，或仅应用到鼠标。保持默认的选择工具，左击钢琴卷帘空白处即可添加音符，右击音符只删除命中的实例，撤销一次即可还原。编排区右键不会继承这一擦除操作。可对照 [FL Studio、Cubase、Live 和 REAPER 的鼠标映射](keymaps/k13.zh.md)及 [Studio One、Pro Tools、Logic Pro 和 Bitwig 的鼠标映射](keymaps/k14.zh.md)。

所有出厂鼠标预设都用双击编排标尺下方的循环色带将循环范围重置为全曲。绑定 `arrangement-ruler` 在 `mouseTarget == arrangement_loop_band` 时响应 `double_left`，执行 `velto.reset_loop_range`，保留当前选择和循环开关状态。要清除已选片段或当前有效的框选范围并保留循环范围，请在标尺菜单中选择**取消选择片段**。也可以单独绑定 `velto.deselect`。菜单会显示生效的绑定。

标尺两行使用 `mouseTarget == arrangement_ruler`。若只想更换重置手势，同时保留普通的标尺单击定位，请将目标保留为循环色带。对于没有预设快照的旧列表，只有整行与原出厂绑定完全一致且没有用户覆盖记录时，Velto 才会将目标迁移到色带。改绑、移除和显式清空的结果都会保留。

要在 FL Studio 布局中自定义混音台快捷键，先选 **FL Studio**。如果鼓层和混音台共用按键，关闭**冲突时保留切层键**即可使用混音台快捷键。开启后，切层键也会参与匹配。应用预设，输入 **My Studio** 并选择**另存为**。保持**保存完整副本**关闭即可只记录相对于基础预设的差异。在默认层查找 `velto.toggle_mixer`，录入新键并移除不需要的绑定。

未改过的预设绑定可随出厂配置更新。重启或升级后，自定义绑定、已移除的绑定和明确清空的列表都会保持原状。要恢复某个快捷键或点击手势，选中当前生效的预设，展开**还原键盘绑定**或**还原鼠标绑定**。将指针悬停在相应行上核对 ID，即可单独还原该行。**重置此预设**会清除这一输入类型的全部个人修改，恢复为所选预设的定义。

选择**新建空预设**可从头配置。**复制预设 JSON** 会复制定义和修改。关联副本需要对应的基础预设，完整副本可单独导入。在**导入预设**中粘贴，点击**预览导入**，核对后再应用。如果 ID 已占用，导入的副本会获得新 ID。未知动作必须完成注册和授权后才能使用。如果保存前其他客户端改动了设置，请在重新加载最新配置后再次应用修改。

## 保存工程

[Velto 键盘预设](../assets/keyboard.json)和八套 DAW 预设都使用以下快捷键。窗口须有焦点，且焦点位于文本框和终端之外。如果**工程源码 → 原始源码**中有草稿，保存工程包前请先将草稿应用到工作副本，或放弃草稿。绑定快捷键不会授予权限。

- **Ctrl+S**（`velto.save`）直接调用 `save_package` 写回当前打开的 `.veltopack`。在共享工作区，这会保存**所有人的待保存修改**。托管会话需要 `edit` 和 `save` 权限。若原工程包尚未记录工程 ID，首次成功保存时会自动写入当前 ID。
- **Ctrl+Shift+S**（`velto.save_as`）打开**另存为…**。在 FL Studio 预设中，此键仅在混音台以外生效。选择新位置，预览后点击**保存并打开**。Velto 会创建独立的工程包，分配新的工程 ID，撤销历史从空白开始，然后打开并聚焦新窗口。原工程保持打开，待保存的修改仍然保留。若新工程包创建成功，但打开或聚焦失败，请先在**设置 → 会话**中查找新工程，再决定是否重试。
- **文件 → 保存副本…**（`velto.copy`）创建历史为空的独立工程包，之后继续编辑原工程。此动作没有出厂快捷键。**另存为模板**（`velto.save_template`）仍是独立动作。

要确认按键的作用，请查看绑定的 `command`。如果自定义的 Ctrl+Shift+S 绑定到 `velto.copy`，按下后仍会保存副本。出厂预设的**另存为**命令是 `velto.save_as`。Velto、FL Studio、Cubase 和 Live 的绑定分别沿用 `velto.copy`、`fl_studio.copy`、`cubase.copy` 和 `live.copy` 这四个 ID。其余五套预设使用预设 ID 加 `.save_as`。当前键盘预设为 Velto 时，要单独还原**另存为**，可在 `set_keymap` 中将 `change` 设为 `{"action":"reset","scope":"keyboard","binding":"velto.copy"}`。

## 缩放与平移

在**设置 → 键盘与鼠标 → 键盘与层**中编辑当前预设的缩放快捷键。Velto 预设用 **Ctrl+Plus** 或 **Ctrl+Equals** 放大，两者都可以同时按住 Shift。**Ctrl+Minus** 缩小，**Ctrl+0** 重置缩放，**F** 让内容适配视图。每种按键组合都有独立绑定。各 DAW 预设保留各自的快捷键和条件。例如，Pro Tools 用 Ctrl+= 显示或隐藏混音台。

键盘缩放作用于有焦点的视图。在编排、钢琴卷帘、步进和独立的曲线面板中，`velto.zoom_in` 和 `velto.zoom_out` 同时缩放两个轴。要单独缩放横轴，可绑定 `velto.zoom_in_x` 和 `velto.zoom_out_x`。要单独缩放纵轴，可绑定 `velto.zoom_in_y` 和 `velto.zoom_out_y`。内嵌曲线跟随所在编辑器。混音台和路由画布等比缩放。**适配**（`velto.fit`）让当前画布显示完整内容，之后仍可继续缩小。**重置缩放**（`velto.zoom_reset`）恢复默认比例。

在**原始源码**中，缩放只调整编辑器字号。适配和重置缩放都会恢复默认字号。普通滚轮操作仍可滚动文本。

滚轮、拖动和双指捏合手势作用于指针下的面板和控件。所有预设共用 `desktop.zoom_bindings`，独立于键盘和鼠标点击列表。下表列出出厂绑定，破折号表示 `when` 为空。

| 手势 | `when` | 命令 | 在分轴缩放画布上的效果 |
| --- | --- | --- | --- |
| `wheel` | `mouseTarget == content` | `view.scroll` | 随滚轮方向滚动 |
| `shift+wheel` | — | `view.scroll_x` | 横向滚动 |
| `drag_middle` | `mouseTarget == content` | `view.pan` | 拖动平移 |
| `ctrl+wheel` | — | `view.zoom_x` | 横向缩放 |
| `ctrl+shift+wheel` | — | `view.zoom_y` | 纵向缩放 |
| `ctrl+alt+wheel` | — | `view.zoom_both` | 双轴缩放 |
| `wheel` | `mouseTarget != content` | `view.zoom_control` | 缩放指针所在滚动条对应的轴 |
| `pinch` | — | `view.zoom_both` | 双轴缩放 |

打开**设置 → 键盘与鼠标 → 鼠标 → 缩放与平移手势**，在**当前生效的手势**中核对各面板的绑定。例如，要在钢琴卷帘的内容区用 Ctrl+滚轮缩放音高轴，可新增一行，将该手势绑定到 `view.zoom_y` 并提高该行的优先级。将 `when` 设为 `panel == piano && mouseTarget == content`。优先级相同时，靠后的行生效。**清空手势**会保存空列表，切换预设后仍为空。**恢复默认手势**只还原这份共享列表。

## 预览和导入

用[指南](guide.zh.md)里的 CLI 试用[编辑预设](../examples/keymaps/editing.json)。该预设将新建工程改为先按 Ctrl+K 再按 Ctrl+N，并在钢琴卷帘中为可选动作 `user.pick` 绑定先按 Ctrl+K 再按 Ctrl+P 的分步快捷键。`removed` 列出的是绑定 ID `velto.copy`，因此该预设移除了**另存为**的 Ctrl+Shift+S，仍继承**保存**的 Ctrl+S。保存前先运行前五行命令，检查是否有冲突或不可用的命令。如果已有 ID 为 `editing` 的预设，请换用新 ID。

```powershell
$preset = Get-Content -Raw .\examples\keymaps\editing.json | ConvertFrom-Json
$query = @{preset = $preset} | ConvertTo-Json -Depth 32
$check = ($query | & $velto get_keymaps - | ConvertFrom-Json).result
$check.preview.conflicts
$check.unavailable
$save = @{settings_version = $check.settings_version
          change = @{action = "save"; preset = $preset}} | ConvertTo-Json -Depth 32
$saved = ($save | & $velto set_keymap - | ConvertFrom-Json).result
@{settings_version = $saved.settings_version
  change = @{action = "switch"; id = "editing"}} | ConvertTo-Json | & $velto set_keymap -
```

导入和切换预设都不会执行命令、安装代码或授予权限。即使缺少 `user.pick` 等命令，预设也会保留相应绑定。响应的 `unavailable` 和 `mouse_unavailable` 字段分别列出这些键盘和鼠标绑定的 ID。安装受信任的动作仍须[单独授权](automation.zh.md)。

## 读取、比较和分享

在 CLI 或 MCP 中调用 `get_keymaps`。省略 `id` 和 `preset` 即可查看当前生效的两份列表，即使它们来自不同的预设。传入 `id` 可预览指定预设，传入 `preset` 可在保存前校验 JSON 对象。绑定无效时，诊断会尽量标明列表中的行索引、绑定 ID 和条件。

- `presets` 列出内置和本地定义。`active` 和 `active_mouse` 分别标明选中的键盘和鼠标预设。`preview.keys` 和 `mouse_preview.keys` 分别按生效顺序列出绑定。两份列表均可按 `binding`、`command` 或 `key` 筛选。可以试试 `{"command":"note.create_at_pointer"}`、`{"key":"double_left"}` 或完整的分步快捷键。查询会统一修饰键顺序和拼写。
- 每份预览的 `sources` 将绑定 ID 映射到定义它的预设。个人修改标为 `user`，从另一套预设保留的键盘绑定标为 `retained`。`added`、`changed` 和 `removed` 按 ID 列出与当前列表的差异。
- 每份 `conflicts` 最多列出 512 对冲突。较长的按键序列可能延迟较短的序列（`chord_prefix`）。物理键和逻辑键可能重合（`physical_logical`）。同一目标上的单击和双击若使用相同的鼠标按键与修饰键，就会争用第一次单击。键盘预览会排除条件不可能同时成立的组合，例如要求不同编辑器同时获得焦点的绑定。条件有交集或检查器无法证明互斥时仍会提示，同键不同条件标为 `conditional`。两条绑定同时可用时，优先级高者生效（`priority`），同级时靠后的行生效（`last_row`）。已禁用的行不参与竞争。
- 复制 `preset` 即可分享含个人修改的当前组合或指定预设。混合搭配的关联副本继承键盘预设，单独保存完整鼠标列表。指定 `flatten: true` 可让键鼠两套绑定都独立于基版。导入改过的内置预设前，请给它一个新 ID。

## 写入本地偏好

向 `set_keymap` 传入上次返回的 `settings_version` 和一个 `change` 对象。每次写入成功都会返回 `active`、`active_mouse` 和下次写入所用的 `settings_version`。发生冲突时重新读取并合并修改。引擎会在替换文件前再次核对内容。写入失败时，当前生效的配置保持不变。通过 `set_settings` 整体写入桌面偏好时，若新旧任一配置含 `keymaps`，也须提供版本。

| `change.action` | 其他字段 | 结果 |
| --- | --- | --- |
| `save` | `preset` | 创建或更新用户预设定义，保留已有本地修改。 |
| `clone` | `id`、`new_id`、`name`、可选的 `inherit` | 另存一份含修改的副本。使用当前键盘预设的 ID 可复制混合搭配。将 `inherit` 设为 false 可生成独立副本。 |
| `rename` | `id`、`name` | 重命名用户预设，ID 不变。 |
| `switch` | `id`、可选的 `scope` 和 `keep_switches` | 选择 `both`（默认）、`keyboard` 或 `mouse`。切换键盘时，省略 `keep_switches` 会沿用上次选择。首次遇到冲突时预设优先。设为 true 可让切层键也参与匹配。 |
| `replace` | `keys` | 替换当前键盘基础层列表。传入空数组可清空，重启或升级后仍保持清空状态。 |
| `replace_mouse` | `mouse` | 替换当前鼠标点击绑定。传入空数组可清空点击绑定，重启或升级后仍保持清空状态。共用的导航手势保持不变。 |
| `reset` | 可选的 `binding` 和 `scope` | 按 ID 撤销一条个人修改，或撤销全部个人修改。范围可选 `keyboard`（默认）、`mouse` 或 `both`。 |

已获批准的 Python 动作读取预设需要 `ui.read`，写入需要 `keyboard.write`。每次调用只提交一项修改，与预览、工程编辑和其他动作分开执行。

```python
def run(ctx):
    state = ctx.keyboard.get_keymaps(id="editing")
    ctx.keyboard.set_keymap(state.settings_version, "switch", id="editing", scope="keyboard")
```

## 文件格式与继承

[共享 Rust 模型](../protocol/src/keyboard/presets.rs) 使用同一个解析器处理内置、用户和导入的第 1 版格式。可以从 `{"schema":1,"id":"mine","name":"My map","version":1,"keys":[]}` 开始。可选的 `platform` 和 `reference` 描述来源。每条[绑定](keyboard.zh.md)都拥有唯一且非空的 `id`，并保留 `key`、`command`、`when`、`args`、`trigger`、`enabled`、`priority`、`physical` 以及可选的轻点长按和外观字段。

要继承另一套预设，按示例在 `base` 中指定其 ID 和正整数版本号。已安装的基础预设可以比指定版本更新。基础预设缺失、版本过旧或循环继承都会导致校验失败。`keys` 中的绑定若与继承的绑定 ID 相同，就会在原位置替换整行。新 ID 则追加到末尾。用 `removed` 指定要移除的继承 ID，用 `enabled: false` 保留但禁用一行，用 `clear: true` 排除所有继承项，升级后也不会恢复。只把覆盖列表设为空仍会继承基础预设。可选的 `order` 按 ID 记录优先顺序的调整。

可选的 `mouse` 数组使用相同的行格式，拥有独立的绑定 ID、`mouse_removed`、`mouse_clear` 和 `mouse_order`。可以用 `left`、`double_left`、`right` 或 `double_right` 等按下手势，配合修饰键和 `when` 条件。由目标本身处理的命令（如 `note.create_at_pointer`）不接受参数。物理键和轻点长按只适用于键盘绑定。

省略 `mouse` 会继承基版的手势。如果整条继承链都没有鼠标定义，切换时会保留当前鼠标选择。显式指定 `"mouse":[]` 会清空继承的手势。Velto 使用[出厂鼠标列表](../assets/mouse.json)。Velto 会保留已保存的 `desktop.mouse_bindings`，包括空列表。若当前选用的预设将失去鼠标定义，请先切换鼠标预设再保存。
