# 键盘和鼠标预设 API

[English](keymaps.md) | 中文

键盘和鼠标可以共用一套预设，也可以分别选择不同的预设。引擎把生效的绑定列表存入 `desktop.keys` 和 `desktop.mouse_bindings`，供输入分发和提示共用。两项选择、预设库和每套预设的本地修改存放在 `desktop.keymaps` 中。切换预设会保留[命名层](keyboard.zh.md)和扩展偏好，不影响工程版本或撤销历史。

## 选择和编辑桌面预设

打开**设置 → 输入**，查看键盘和鼠标各自生效的预设。预览 Velto 或其他 DAW 的布局，核对新增、移除和可能冲突的绑定后再应用。可以一起切换键鼠，也可以只切换键盘或鼠标。要保留当前快捷键并尝试不同的钢琴卷帘手势，只切换鼠标即可。同一个键或手势可在不同的 `when` 条件下执行不同命令。

- [FL Studio、Cubase 和 Ableton Live](keymaps/k02.zh.md) 包含按场景切换和切分的命令。
- [REAPER、Studio One 和 Pro Tools](keymaps/k03.zh.md) 使用 Windows 布局。
- [Logic Pro 和 Bitwig Studio](keymaps/k04.zh.md) 包含 Logic Pro Mac 键位的 Windows 适配版。

要使用 FL Studio 的鼠标手势，可以将 **FL Studio** 同时应用到键盘和鼠标，或仅应用到鼠标。保持默认的选择工具，左击钢琴卷帘空白处即可添加音符，右击音符只删除命中的实例，撤销一次即可还原。编排区右键不会继承这一擦除操作。可对照 [FL Studio、Cubase、Live 和 REAPER 的鼠标映射](keymaps/k13.zh.md)及 [Studio One、Pro Tools、Logic Pro 和 Bitwig 的鼠标映射](keymaps/k14.zh.md)。

在 Velto 鼠标预设中，选中片段或存在有效框选范围时，标尺上的双击绑定（`double_left`，条件为 `mouseTarget == arrangement_ruler`）会执行 `velto.deselect`，保留循环范围。要单独重置循环范围，可另加一条鼠标绑定，例如 `{"key":"shift+left","command":"velto.reset_loop_range","when":"mouseTarget == arrangement_ruler"}`。这个桌面动作没有默认快捷键，执行后循环开关保持原状。标尺菜单会显示可用动作的生效绑定。

要基于 FL Studio 布局自定义混音器快捷键，先选 **FL Studio**。如果鼓层和混音器共用按键，保持**冲突时保留切层键**关闭即可使用混音器快捷键。开启后，切层键也会参与匹配。应用预设，输入 **My Studio** 并选择**另存为**。保持**保存完整副本**关闭即可只记录相对于基础预设的差异。在默认层查找 `velto.toggle_mixer`，录入新键并移除不需要的绑定。可以按 ID 恢复已删除的绑定，也可以重置键盘或鼠标的全部修改。

选择**新建空预设**可从头配置。**复制预设 JSON** 会复制定义和修改。关联副本需要对应的基础预设，完整副本可以单独分享。在**导入预设**中粘贴，点击**预览导入**，核对后再应用。如果 ID 已占用，导入的副本会获得新 ID。未知动作必须完成注册和授权后才能使用。如果保存前其他客户端改动了设置，请在重新加载最新配置后再次应用修改。

## 预览和导入

用[指南](guide.zh.md)里的 CLI 试用[编辑预设](../examples/keymaps/editing.json)。它通过稳定的绑定 ID 把新建工程改为分步快捷键，移除另存副本的快捷键，并在钢琴卷帘中为一个可选动作绑定分步快捷键。先查看前五行命令的输出，再决定是否保存。如果已有 ID 为 `editing` 的预设，请换用新 ID。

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
- 每份 `conflicts` 最多列出 512 对冲突。较长的按键序列可能延迟较短的序列（`chord_prefix`）。物理键和逻辑键可能重合（`physical_logical`）。同一目标上的单击和双击若使用相同的鼠标按键与修饰键，就会争用第一次单击。不同条件（`conditional`）也可能互斥。两条绑定同时可用时，优先级高者生效（`priority`），同级时靠后的行生效（`last_row`）。已禁用的行不参与竞争。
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
| `replace_mouse` | `mouse` | 替换当前鼠标列表。传入空数组可清空手势，重启或升级后仍保持清空状态。 |
| `reset` | 可选的 `binding` 和 `scope` | 按 ID 撤销一条个人修改，或撤销全部个人修改。范围可选 `keyboard`（默认）、`mouse` 或 `both`。 |

已获批准的 Python 动作读取预设需要 `ui.read`，写入需要 `keyboard.write`。每次调用只提交一项修改，与预览、工程编辑和其他动作分开执行。

```python
def run(ctx):
    state = ctx.keyboard.get_keymaps(id="editing")
    ctx.keyboard.set_keymap(state.settings_version, "switch", id="editing", scope="keyboard")
```

## 文件格式与继承

[共享 Rust 模型](../protocol/src/keyboard/presets.rs) 使用同一个解析器处理内置、用户和导入的第 1 版格式。可以从 `{"schema":1,"id":"mine","name":"My map","version":1,"keys":[]}` 开始。可选的 `platform` 和 `reference` 描述来源。每条[绑定](keyboard.zh.md)都拥有唯一且非空的 `id`，并保留 `key`、`command`、`when`、`args`、`trigger`、`enabled`、`priority`、`physical` 以及可选的轻点长按和外观字段。

创建派生预设时，按示例在 `base` 指定 ID 和正整数版本。已安装的较新基版可继续使用。基版缺失、版本过旧或循环继承都会导致校验失败。`keys` 中与基版 ID 相同的绑定会在原位置替换整行，新 ID 则追加到末尾。用 `removed` 指定要移除的继承 ID，用 `enabled: false` 保留但禁用一行，用 `clear: true` 排除所有继承项，升级后也不会恢复。只把覆盖列表设为空仍会继承基版。可选的 `order` 按 ID 记录优先顺序的调整。

可选的 `mouse` 数组使用相同的行格式，拥有独立的绑定 ID、`mouse_removed`、`mouse_clear` 和 `mouse_order`。可以用 `left`、`double_left`、`right` 或 `double_right` 等按下手势，配合修饰键和 `when` 条件。由目标本身处理的命令（如 `note.create_at_pointer`）不接受参数。物理键和轻点长按只适用于键盘绑定。

省略 `mouse` 会继承基版的手势。如果整条继承链都没有鼠标定义，切换时会保留当前鼠标选择。显式指定 `"mouse":[]` 会清空继承的手势。Velto 使用[出厂鼠标列表](../assets/mouse.json)。Velto 会保留已保存的 `desktop.mouse_bindings`，包括空列表。若当前选用的预设将失去鼠标定义，请先切换鼠标预设再保存。
