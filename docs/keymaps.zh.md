# 键位预设 API

[English](keymaps.md) | 中文

预设提供按顺序排列的基础层绑定。桌面会保留[命名层](keyboard.zh.md)、鼠标手势和扩展偏好。引擎把当前列表存入 `desktop.keys`，供按键分发和快捷键提示共用。预设库和每套预设的本地修改存放在 `desktop.keymaps` 中。这些修改不影响工程版本或撤销历史。

## 选择和编辑桌面预设

打开**设置 → 键盘与层 → 快捷键预设**。标题显示当前生效的预设。选择其他项可查看预览，支持按按键、命令或来源搜索。核对新增、移除和可能冲突的绑定后，点击**应用预设**。同一个键可在不同的 `when` 条件下执行不同命令。命名演奏层和鼠标手势独立保留。

- [FL Studio、Cubase 和 Ableton Live](keymaps/k02.zh.md) 包含按场景切换和切分的命令。
- [REAPER、Studio One 和 Pro Tools](keymaps/k03.zh.md) 使用 Windows 布局。
- [Logic Pro 和 Bitwig Studio](keymaps/k04.zh.md) 包含 Logic Pro Mac 键位的 Windows 适配版。

要基于 FL Studio 布局自定义混音器快捷键，先选 **FL Studio**。如果鼓层和混音器共用按键，保持**冲突时保留切层键**关闭即可使用混音器快捷键。开启后，切层键也会参与匹配。应用预设，输入 **My Studio** 并选择**另存为**。保持**保存完整副本**关闭即可只记录相对于基础预设的差异。在默认层查找 `velto.toggle_mixer`，录入新键并移除不需要的绑定。要恢复已删除的绑定，展开**还原绑定**并选择对应行。**重置此预设**会清除当前预设的全部本地覆盖。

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

导入不会执行命令、安装代码或授予权限。即使缺少 `user.pick` 等命令，预设也会保留相应绑定。响应的 `unavailable` 字段列出这些绑定的 ID。安装受信任的动作仍须[单独授权](automation.zh.md)。

## 读取、比较和分享

在 CLI 或 MCP 中调用 `get_keymaps`。省略参数即读取当前预设。传入 `id` 可预览另一套预设，传入 `preset` 可在保存前校验 JSON 对象。绑定无效时，诊断会尽量标明行索引、绑定 ID 和条件。

- `presets` 列出内置和本地定义。`active` 标明选中的预设。`preview.keys` 是按生效顺序排列的绑定。可按 `binding`、`command` 或 `key` 筛选，也可输入完整的分步快捷键。按键查询会统一修饰键顺序和拼写。
- `preview.sources` 将绑定 ID 映射到定义它的预设。个人修改标为 `user`，从另一套预设保留的绑定标为 `retained`。`added`、`changed` 和 `removed` 按 ID 列出与当前预设的差异。
- `preview.conflicts` 最多列出 512 对冲突。较长的按键序列可能延迟较短的序列（`chord_prefix`）。物理键和逻辑键可能重合（`physical_logical`）。不同条件（`conditional`）也可能互斥。两条绑定同时可用时，优先级高者生效（`priority`），同级时靠后的行生效（`last_row`）。已禁用的行不参与竞争。
- 复制 `preset` 即可分享含个人修改的预设。派生预设通常需要对应的基版。指定 `flatten: true` 可导出独立副本。导入改过的内置预设前，请给它一个新 ID。

## 写入本地偏好

向 `set_keymap` 传入上次返回的 `settings_version` 和一个 `change` 对象。每次成功写入后，请使用新版本。发生冲突时重新读取并合并修改。引擎会在替换文件前再次核对内容。写入失败时，当前生效的配置保持不变。通过 `set_settings` 整体写入桌面偏好时，若新旧任一配置含 `keymaps`，也须提供版本。

| `change.action` | 其他字段 | 结果 |
| --- | --- | --- |
| `save` | `preset` | 创建或更新用户预设定义，保留已有本地修改。 |
| `clone` | `id`、`new_id`、`name`、可选的 `inherit` | 另存一份含修改的副本。将 `inherit` 设为 false 可生成独立副本。 |
| `rename` | `id`、`name` | 重命名用户预设，ID 不变。 |
| `switch` | `id`、可选的 `keep_switches` | 切换预设。省略该选项会沿用上次选择。首次遇到冲突时预设优先。设为 true 可让切层键也参与匹配。因冲突暂时隐藏的切层键在没有该冲突的布局中仍可使用。 |
| `replace` | `keys` | 替换当前基础层列表，包含个人覆盖项。传入空数组可清空，重启或升级后仍保持清空状态。 |
| `reset` | 可选的 `binding` | 按 ID 撤销一条个人修改，或撤销当前预设的全部个人修改。 |

已获批准的 Python 动作读取预设需要 `ui.read`，写入需要 `keyboard.write`。每次调用只提交一项修改，与预览、工程编辑和其他动作分开执行。

```python
def run(ctx):
    state = ctx.keyboard.get_keymaps(id="editing")
    ctx.keyboard.set_keymap(state.settings_version, "switch", id="editing")
```

## 文件格式与继承

[共享 Rust 模型](../protocol/src/keyboard/presets.rs) 使用同一个解析器处理内置、用户和导入的第 1 版格式。可以从 `{"schema":1,"id":"mine","name":"My map","version":1,"keys":[]}` 开始。可选的 `platform` 和 `reference` 描述来源。每条[绑定](keyboard.zh.md)都拥有唯一且非空的 `id`，并保留 `key`、`command`、`when`、`args`、`trigger`、`enabled`、`priority`、`physical` 以及可选的轻点长按和外观字段。

创建派生预设时，按示例在 `base` 指定 ID 和正整数版本。已安装的较新基版可继续使用。基版缺失、版本过旧或循环继承都会导致校验失败。`keys` 中与基版 ID 相同的绑定会在原位置替换整行，新 ID 则追加到末尾。用 `removed` 指定要移除的继承 ID，用 `enabled: false` 保留但禁用一行，用 `clear: true` 排除所有继承项，升级后也不会恢复。只把覆盖列表设为空仍会继承基版。可选的 `order` 按 ID 记录优先顺序的调整。
