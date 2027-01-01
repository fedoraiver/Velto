# 触摸推子回到起点时可能写入中途的增益

[English](128fab5a-96b0-4e24-8c14-d4c7a4b3e4b2-console-touch-return.md) | 中文

## 触发条件与原因

电机刚反馈位置后触摸推子，移开后又在松手前回到原位。原先的 100 毫秒回声过滤会将回程消息与近期电机反馈比较。相同的位置被丢弃，导致松手时仍准备提交中途的预览值。

## 修复与检查

[控制台逻辑](../../engine/src/session/midi_ports/console/surface.rs)忽略未触摸时的电机移动，触摸期间暂停电机反馈。手势中回到起始位置会清空预览。只有亮灯消息使用回声历史，松开按键始终会清除按下状态。

[回归用例](../../engine/src/session/midi_ports/console/tests.rs) `console_touch_returning_to_the_motor_position_is_a_no_op` 模拟拖动后回送原始电机消息，要求预览为空且松手时不生成增益命令。模拟手势回归通过。检查源码确认，只有用户触摸推子时，控制台才接受该推子的输入。尚未验证实物设备的延迟回声。参见[控制台设置](../midi-ports.zh.md)。
