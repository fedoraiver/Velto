# 删除轨道后残留了插件声明

[English](8f197a20-ad6c-4782-8fd4-07ff0b637ce7-track-device-deletion.md) | 中文

## 触发条件与原因

插件启动失败后，删除所在轨道会返回 `Unknown plugin insert. Move or remove its device first.`。修复前，Windows 上的 Analog Lab V 和 macOS 上的 Splice INSTRUMENT 都复现了该问题。先移除设备就能继续删轨。

[轨道编辑器](../../engine/src/edit.rs)移除了轨道块内的插槽。顶层 `plugin_device` 仍引用该插槽，[解析器](../../engine/src/format.rs)因而拒绝了候选文本。报错行号指向悬空的设备声明。即使宿主没有运行，也会触发此错误。此外，[保存校验](../../engine/src/session/plugin_history/devices.rs)会阻止普通源码编辑改变设备位置。

## 修复

按轨道上的实例 ID [移除设备声明](../../engine/src/edit/plugin_devices.rs)、自动生成的显示注释、状态引用、乐器键位和仅属于主轨的声部。根据原工程解析[曲线目标](../../engine/src/edit/track_versions/bindings.rs)。保留共享曲线源、无关的网络声明和其他轨道的设备，即使插槽同名或快照内容相同。若有传入路由、其他轨道上的共享声部，或保留的曲线仍依赖将删除的驱动曲线，则拒绝此次编辑。

[会话](../../engine/src/session.rs)和[事务](../../engine/src/transaction.rs)只允许移除明确的删轨命令所涉及的设备。提交为一个撤销步骤前，检查保留的设备位置与状态引用，并[核验被移除的快照](../../engine/src/session/plugin_history.rs)。直接写入源码仍受原有约束。[脚本](../../engine/src/automation/mod.rs)删除含设备的轨道时需要 `plugins.write` 权限。

## 验证与边界

macOS 在 `7174a281` 上通过了全部 8 项删轨引擎检查。[会话回归测试](../../engine/src/session/plugin_history/tests.rs)覆盖未加载的 VST3、预览、状态偏移、侧链、共享快照、撤销、重做和重新打开工程。[草稿回归测试](../../engine/src/session/managed/last_client_tests.rs)检查重新打开保留的草稿后能否撤销。[文本测试](../../engine/src/edit.rs)和[网络测试](../../engine/src/edit/network/tests.rs)比较完整文档。

在 `bd04a3b6` 上，两端都通过了同一组操作。测试时没有预先移除设备，直接删轨后撤销一次，再重做。每步都保存，随后仅复制各步保存的 `.veltopack` 工程包，分别独立打开。三份工程中的设备数依次为 0、1、0。

- **Windows。** 在工程副本中使用旧版 VST3 桥接程序加载 Analog Lab V，复现了总线配置被拒的错误。首次保存写入了工程 ID。使用稳定的工程 ID 重新比对后，确认一次撤销就能逐字恢复删轨前的源码。
- **macOS。** 此前启动宿主时权限被拒。实测通过 MCP 使用 Splice INSTRUMENT 的静态身份放置设备，全程未加载插件。

这些检查验证了工程编辑和保存重开。原生插件能否成功加载并处理音频仍未验证。

相关案例包括[删除轨道时引号内的斜杠](1e965ab9-0fe6-40fb-aead-7fa92a31e0e0-track-deletion-quoted-slashes.zh.md)和 [VCA 内穿插的网络声明](dbf5354b-1d28-48cf-beaa-77d2b5c625ff-vca-network-marker.zh.md)。

macOS 测试编译还发现，基准示例把编辑模块嵌在另一个模块里。删除绑定的辅助函数原来用绝对路径限定可见性，编译该示例时报 E0433。现在它通过两级父模块限定到同一个编辑模块，在两个入口下都保持原有的访问范围。可用 Cargo 的示例编译检查复核，无需运行基准。
