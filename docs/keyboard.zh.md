# 键盘与层

[English](keyboard.md) | 中文

## 修改或移除快捷键

打开**设置 → 键盘与鼠标**，选中**默认**或具名层。修改按键或按键序列、命令、目标层、触发方式和条件，然后应用更改。例如，可以用两步按键序列切换钢琴层，也可以把目标改成自建层，或点击**移除**腾出原按键。按住按键临时切层后，松开原物理键或窗口失焦都会退出临时层。

初始配置取自[出厂绑定](../assets/keyboard.json)和[键位顺序](../assets/keyboard-layouts.json)。保存的绑定列表和层列表分别替换各自的默认值，空列表也会保留。点击**恢复默认**可以找回出厂设置。下表列出的是出厂预设。

## 用电脑键盘演奏

先在[工作室](studio.zh.md)中选择轨道，关闭设置并点击文本框外的区域。主窗口的状态栏和分离窗口的顶部会显示各自的当前层。

| 按键 | 默认绑定的效果 |
| --- | --- |
| F8 | 切换钢琴层 Piano。按 A 演奏 MIDI 音高 60。物理键 A W S E D F T G Y H U J K O L P 依次升高一个半音。 |
| 钢琴层中的 Z 或 X | 将随后演奏的音符降低或升高一个八度。 |
| 按住 F9 | 进入鼓层 Drums，用第 10 通道演奏主键行 A 到 L 的各键，起始音高为 36。松开 F9 回到上一层。 |
| Esc | 优先取消序列或当前操作、重置演奏层并释放音符。没有待取消操作时，出厂绑定关闭最近激活的一个浮窗。 |

每个窗口都有独立的层栈。两个键可以演奏同一音高。即使中途换层、换目标或换八度，松键时也只会结束这次按键启动的音符。进入文本输入、切换焦点、关闭窗口或替换配置都会取消按住的演奏键。系统自动重复按键不会触发额外发声。

实时演奏要求引擎支持 `midi_input`。界面通过独立的 `/v1` 持久连接发送消息。队列满、请求失败或排队的事件过期时，客户端会丢弃旧事件并关闭该连接。引擎必须在连接断开时释放该连接的音符。查看状态栏后，可以重新按键重试。

## 编辑键盘

1. 打开**设置 → 键盘与鼠标**，选择默认层或具名层。**新建层**会创建一个空层。**复制层**会为副本分配独立 ID。在**层设置**中修改名称、图标、父层、未匹配时的行为、条件或 MIDI 默认值。删除层时会移除指向该层的切换绑定，并解除子层与它的继承关系。
2. 在键盘图中选键，也可以搜索或展开**全部绑定**。图外的按键也能通过**添加绑定**配置。**物理键**按固定位置匹配，**逻辑键**按键盘布局报告的键名匹配。**录制**最多捕获八组按键。点击**使用按键**接受录入的按键序列，或按 Esc 取消录制。
3. 选择命令，编辑 JSON 参数并指定触发方式、优先级、条件、标签和颜色。切换层时，可以从列表中选择目标层。条件不同的绑定可以共用按键。右键点击键盘图中已绑定的音符可试听原设置，点击**试听**则试用编辑后的参数。点击**应用**保存绑定。**复制绑定**会创建带独立 ID 的草稿。
4. 用**导出到剪贴板**备份配置。**编辑 JSON**打开当前配置，**导入 JSON**打开空白输入框供粘贴。**应用 JSON**会在验证通过后替换两份列表。**恢复默认**会重置两份列表。桌面偏好单独保存，不影响工程版本或撤销历史。重启后，活动层和临时调整的 MIDI 参数会重置。

## 映射音阶

在**设置 → 键盘与鼠标 → 键盘与层**中选择钢琴层 Piano 或新建一层，启用**音阶映射**。选择**大调**，将根音设为 **D**、起始八度设为 **3**，再选择**主键行**。键盘图会立即更新。A、S、D 分别对应 MIDI 音高 50、52、54，K 从下一个八度的 62 开始。层内的八度和移调调整仍然会作用于这些音高。

- **钢琴键序**沿用默认钢琴层的物理键顺序。**主键行**使用 A 到 L，**三行排列**接着向上使用 Q 到 P 和 1 到 0。**自定义键序**接受 1 至 64 个互不重复、用空格分隔的物理键名，不含修饰键和 Esc。映射最高到 MIDI 音高 127。
- **单独改一个键。** 点击 S，修改音符或另选命令，点击**应用**。更换音阶时该绑定会保留，移除它即可恢复音阶映射。只要条件匹配，现有绑定就会优先于音阶映射，包括旧配置中的音符绑定。较长的按键序列仍然优先。关闭映射会保留手工设置的绑定。
- **设置字段。** 层用 `mapping` 对象保存映射。`root` 是从 0（C）到 11（B）的音级编号，`octave` 采用 C4 = 60 的约定。每个键依次升高一个音阶级数。`scale` 可选 `chromatic`、`major`、`natural_minor`、`harmonic_minor`、`dorian`、`phrygian`、`lydian`、`mixolydian`、`locrian`、`major_pentatonic`、`minor_pentatonic` 和 `blues`。`layout` 可选 `piano`、`home_row`、`rows` 和 `custom`。选择 `custom` 时在 `keys` 中填写键序，例如 `"a s d f g h j k"`。

## 为一次快捷键或长按临时切层

- **单次切层。** 将一个键绑定到 `layer.oneshot`，再选择目标层。按下并松开切换键后，当前窗口显示**单次**，直到下一次快捷键匹配完成、未匹配或被取消。修饰键和自动重复按键不计入次数，多步快捷键算作一次。即使已经回到上一层，松键时仍会释放原先的音符。
- **短按与长按。** 在默认层的键盘图中选择空格，保留**播放 / 暂停**，选择**短按与长按**，将目标层设为 Piano 并点击**应用**。在阈值前松开可播放或暂停，按住达到阈值则临时进入钢琴层，直到松开空格。启用**按下其他键时立即切层**后，即使快速按下空格和 A，也会先切到钢琴层再查找 A。关闭该选项即可只按时长判断。未启用此功能时，默认空格绑定仍在按下时立即执行。
- **计时与取消。** 给按下绑定添加 `tap_hold`，其中 `layer` 指定临时层，阈值可设为 1 至 5000 毫秒，默认 200 毫秒。`on_other_key` 默认为 true。多步序列从最后一步开始计时。短按与长按会接管按下和松开两个事件。短按执行前会再次检查绑定和已安装操作的条件。Esc 优先取消等待中的序列，否则清除本窗口的层和待判定的短按。失去焦点会取消临时切层，不触发短按。

## 绑定和层规则

基础绑定保存在 `desktop.keys`，具名层保存在 `desktop.layers`。试用下方示例前，请先导出当前配置。示例会替换整套键盘配置。通过程序修改时，先用 `get_settings` 读取设置，调用 `set_settings` 时保留其他桌面字段。

```json
{
  "keys": [
    {"id":"lead-switch","key":"f8","command":"layer.toggle","args":{"layer":"lead"}},
    {"id":"lead-once","key":"f7","command":"layer.oneshot","args":{"layer":"lead"}},
    {"id":"play-or-lead","key":"space","command":"velto.play","tap_hold":{"layer":"lead","threshold_ms":200,"on_other_key":true}},
    {"id":"settings","key":"ctrl+k ctrl+s","command":"velto.settings","when":"windowFocus"}
  ],
  "layers": [
    {
      "id":"lead","name":"Lead","icon":"L","fallback":"inherit",
      "mapping":{"scale":"major","root":2,"octave":3,"layout":"home_row"},
      "midi":{"target":"selected_track","channel":1,"velocity":100},
      "bindings":[
        {"id":"middle-c","key":"a","physical":true,"command":"midi.note","args":{"note":60},"label":"C4","color":[90,150,175]},
        {"id":"triad","key":"s","command":"midi.chord","trigger":"hold","args":{"notes":[60,64,67],"targets":["keys","pad"]}},
        {"id":"pedal","key":"d","command":"midi.sustain","args":{"targets":["keys","pad"]}},
        {"id":"expression","key":"f","command":"midi.cc","args":{"controller":11,"value":55,"release_value":127}},
        {"id":"up","key":"x","command":"midi.octave","args":{"delta":1}},
        {"id":"quiet","key":"f12","command":"midi.panic"}
      ]
    }
  ]
}
```

- **绑定。** ID 在层内标识一条绑定。缺少 ID 时由界面分配。必填字段是 `key` 和 `command`。可选字段包括 `args`、`when`、`physical`、`label`、`color`（RGB 字节）、`enabled`（默认开启）、`priority`（默认 0）和 `trigger`（`press`、`release` 或 `hold`）。在同一层内，Velto 选择符合条件的最长序列。序列相同时，优先级最高的绑定生效，同级时选最后一条。按下按键时，Velto 从按下和按住动作中选择一个，同时选定松键时要执行的动作。按住动作只触发一次，可以临时切层或演奏音符。
- **条件。** 绑定和层都遵循[快捷键规则](studio.zh.md)。查找时跳过条件不成立的层。快捷键可以向[已安装的操作](automation.zh.md)传入参数对象。操作本身的条件以及引擎的信任和权限检查仍然有效。
- **查找。** 从栈顶开始。`inherit` 先查找 `extends` 指定的父层，再查找栈中更低的层和默认层。循环继承和未知父层无效。未匹配时遇到 `block` 就拦截该键，遇到 `passthrough` 就将按键留给界面控件。Esc 始终可用。
- **层命令。** `layer.activate` 替换层栈，`layer.push` 压入一层，`layer.toggle` 添加或移除栈顶的指定层，`layer.hold` 在松开时移除自己压入的那一层。以上命令均用 `{"layer":"lead"}` 指定目标 ID。`layer.pop`、`layer.reset`、`layer.next` 和 `layer.previous` 无需参数。循环切换时包括默认层。
- **路由。** 在层的 `midi` 默认值或逐键 `args` 中将 `channel` 设为 1 至 16。用 `target` 指定一个目标，或用 `targets` 数组指定多个不同的目标。目标可以是 `selected_track` 或轨道 ID。在**层设置**里，用**目标**旁的 **+** 添加轨道 ID，用 **−** 移除。逐键设置会覆盖层的默认路由。在示例工程中按 F8，按住 D，再按下并松开 S，即可让 keys 和 pad 两条轨道上的和弦持续到 D 松开。
- **音符。** 对 `midi.note` 和 `midi.note_on`，将 `note` 设为 0 至 127 的整数。`midi.chord` 接收非空的整数数组 `notes`，每个音高只能出现一次。可用 `velocity` 覆盖力度，取值为 1 至 127。松键时整组自动释放。仅在松键时触发的音符会短暂发声。配对的 `midi.note_off` 使用原触发 ID。若单独绑定到另一个键，则释放所有包含指定音高的音符组。省略 `note` 时释放本窗口所有按住的音符。`midi.panic` 清除本窗口的音符和控制器值。
- **控制器。** `midi.sustain` 按住时延音。`midi.cc` 接收 `controller` 和 `value`，可用 `release_value` 指定松键时的值。`midi.program_change` 用 `program` 选择之后音符的音色。`midi.pitch_bend` 和 `midi.aftertouch` 接收 `value`，松开时复位。范围和内置乐器映射见[实时演奏](guide.zh.md)。
- **调整。** 向 `midi.octave`（−10 至 10 个八度）、`midi.transpose`（−127 至 127 个半音）、`midi.velocity` 或 `midi.channel` 传入绝对值 `value` 或相对变化量 `delta`。调整到达上下限时停止。若移调后有任一音高低于 0 或高于 127，Velto 会忽略整次按键。`midi.target` 接收 `target` 或 `targets`。这些调整只影响本窗口当前层后续发送的消息。
