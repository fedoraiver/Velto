# VCA 推子读取拖动状态时无法通过编译

[English](ef2d34de-3b99-4a50-be83-b5474db2cbfd-vca-drag-state.md) | 中文

## 触发条件与原因

使用 egui 0.36.2 编译混音台时出现 E0277。临时状态方法 `remove_temp` 要求类型有默认值，而 [VCA 拖动状态](../../ui/src/panels/mixer/vca/controls.rs)只在按下后产生，包含帧号和增益。

## 修正

在一次数据访问中读取可能存在的拖动状态并移除条目。仅当同一控件仍持有有效拖动时才重新写入。发送编辑前，检查初次按下、松开、指针丢失情况和工程修订号。

## 验证

[无窗推子回归](../../ui/src/panels/mixer/vca/tests.rs)检查预览、松开时只提交一次、指针丢失和修订号变化。每个模拟帧结束后清除未使用的纹理增量，详见 [egui 输入测试在断言后退出时中断](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.zh.md)。原生窗口和平台指针捕获仍待验证。

修正后 Windows 测试构建成功。无窗推子检查通过，包括取消拖动和修订号变化后松开指针。
