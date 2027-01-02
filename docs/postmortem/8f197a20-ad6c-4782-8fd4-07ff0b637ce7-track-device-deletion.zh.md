# 删除轨道后残留了插件声明

[English](8f197a20-ad6c-4782-8fd4-07ff0b637ce7-track-device-deletion.md) | 中文

## 触发条件与原因

插件启动失败后，删除所在轨道会返回 `Unknown plugin insert. Move or remove its device first.`。修复前，Windows 上的 Analog Lab V 和 macOS 上的 Splice INSTRUMENT 都复现了该问题。先移除设备就能继续删轨。

[轨道编辑器](../../engine/src/edit.rs)移除了轨道块内的插槽。顶层 `plugin_device` 仍引用该插槽，[解析器](../../engine/src/format.rs)因而拒绝了候选文本。报错行号指向悬空的设备声明。即使宿主没有运行，也会触发此错误。此外，[保存校验](../../engine/src/session/plugin_history/devices.rs)会阻止普通源码编辑改变设备位置。

## 修复

按轨道上的实例 ID [移除设备声明](../../engine/src/edit/plugin_devices.rs)、自动生成的显示注释、状态引用、乐器键位和仅属于主轨的声部。根据原工程解析[曲线目标](../../engine/src/edit/track_versions/bindings.rs)。保留共享曲线源、无关的网络声明和其他轨道的设备，即使插槽同名或快照内容相同。若有传入路由、其他轨道上的共享声部，或保留的曲线仍依赖将删除的驱动曲线，则拒绝此次编辑。

[会话](../../engine/src/session.rs)和[事务](../../engine/src/transaction.rs)只允许移除明确的删轨命令所涉及的设备。提交为一个撤销步骤前，检查保留的设备位置与状态引用，并[核验被移除的快照](../../engine/src/session/plugin_history.rs)。直接写入源码仍受原有约束。[脚本](../../engine/src/automation/mod.rs)删除含设备的轨道时需要 `plugins.write` 权限。

## 验证与边界

静态检查确认了两处拒绝编辑的路径。[会话回归测试](../../engine/src/session/plugin_history/tests.rs)覆盖未加载的 VST3、预览、状态偏移、侧链、共享快照、撤销、重做和重新打开工程。[草稿回归测试](../../engine/src/session/managed/last_client_tests.rs)检查重新打开保留的草稿后能否撤销。[文本测试](../../engine/src/edit.rs)和[网络测试](../../engine/src/edit/network/tests.rs)比较完整文档。尚待编译、运行这些测试，并在修复后重新验证两端原生插件启动失败时的删轨操作。

相关案例包括[删除轨道时引号内的斜杠](1e965ab9-0fe6-40fb-aead-7fa92a31e0e0-track-deletion-quoted-slashes.zh.md)和 [VCA 内穿插的网络声明](dbf5354b-1d28-48cf-beaa-77d2b5c625ff-vca-network-marker.zh.md)。
