# 启用的插件导致冻结无法提交

[English](c2e0d433-27bd-4349-a9a8-f6bf9af28c3b-hosted-freeze-bypass.md) | 中文

## 触发条件与根因

[带插件轨道的冻结](../hosted-freeze.zh.md)预览接受了启用插入设备的轨道。写入时却报错 `Use edit_plugin_device to change a plugin device or its state.`。对等价的已保存文本执行解冻也会在同一检查处失败。原有工程包回归使用了已旁通的设备，因此实际生效的开关从未改变。

冻结生成的放置实例处于活动状态时，[解析器](../../engine/src/format.rs)会强制让旁通生效。源码里仍写着 `on`。[设备保护逻辑](../../engine/src/session/plugin_history/devices.rs)比较整个解析后的设备，其中包括实际生效的旁通值，因而拒绝了合法切换。如果所有比较都忽略这个字段，普通文本编辑就能在原开关被遮蔽时改写它。

## 修正

对[冻结、解冻及相应历史步骤的重放](../../engine/src/session.rs)，核对状态索引并在内存中逆转放置实例的变化。解冻会保留媒体声明。逆转冻结还需扣除唯一新增的包内媒体声明，核对其 ID 和路径是否匹配。剩余文本必须逐字节一致，包括每个设备、插槽、状态以及无关轨道。普通编辑仍需通过设备检查，并保留被遮蔽的开关。

## 验证与边界

[手工构造终态的回归](../../engine/src/exports/freeze_tests.rs)为已启用的插件链提供不透明的成员字节和不含样本的元数据对象，检查提交、拒绝篡改设备和状态、全局撤销与重做、重新打开、解冻、撤权，以及其他写入方替换工程包后的回滚。[权限回归](../../engine/src/automation/events/tests.rs)检查原授权代次和请求的插件权限是否一直保留到任务完成。

这些回归在 macOS arm64 上使用合成元数据和被动会话通过。未启动宿主、显示授权提示、解码媒体或验证 Windows 的发布流程。

相关案例 · [轨道冻结后素材仍未准备](68547ab5-bba6-458e-9665-5e123cfa0d9c-unprepared-track-freeze.zh.md) · [在推子前冻结](13c311a5-97b3-4ba9-9bb4-c9290fe4119c-freeze-before-fader.zh.md) · [保留非活动 ARA 引用](112427a5-4a18-48fa-9524-e122f48e5f10-frozen-media-ara-references.zh.md)
