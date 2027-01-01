# 桌面信任策略变化后插件操作仍重复确认

[English](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.md) | 中文

## 症状与复现

用户把产品要求从逐次批准改为默认信任本机桌面操作。只判断 `client=gui` 会使普通连接有机会冒充桌面。

## 原因与修复

通过继承的私有通道，将每条连接的挑战值与界面子进程对应。只有经验证桌面直接发起的相应操作免确认。加载工程、导入绑定或普通脚本均不获权。自动保存状态和无障碍访问仍独立授权。

## 验证与边界

子进程连接、查找和编辑器权限用例用模拟身份通过。保留伪造标签和过期代次的反例。这里只验证 Velto 的判定路径。进程隔离不提供沙箱，也不能消除厂商许可框。

核对位置 · [plugin_host.rs](../../engine/src/session/plugin_host.rs) · `aadb366` · `f827710`

相关案例 · [乐器宿主崩溃后回退到内置音色](b1c39b3f-baeb-4ef0-a104-deec2488c0e9-instrument-fallback-after-crash.zh.md) · [重启引擎后无法打开已保存的设备](2bbec8a1-febd-446f-932c-be801161fbbb-cold-plugin-catalog.zh.md)

## 需求变化涉及 Windows x64 本机批准

符合条件的本机调用方现在可以请求用户记住核验过的原生模块。[信任存储](../../engine/src/plugins/trust.rs)把选择绑定到设置范围和确切的二进制身份。只有通过核验的桌面直接请求才能列出或撤销记录。受管会话还需要全局插件和文件权限。嵌套动作、脚本、离线请求和远程参与者均不继承记忆批准。

[分发检查](../../engine/src/session/plugin_editor/events/tests.rs)使用模拟桌面。[存储测试](../../engine/src/plugins/trust/tests.rs)使用临时记录。原生弹窗和真实账户存储仍未验证。另见 [ARA 启动期间取消](9fed7934-9834-475b-b854-aba404a546fc-ara-trust-cancellation.zh.md)。

[信任面板回归](../../ui/src/preferences/plugin_trust.rs)最初在释放帧时触发了[无窗纹理增量断言](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.zh.md)。测试现在先清理无人消费的增量，再检查显示路径、原始值和撤销请求中的记录标识。

隔离的名单与撤销分发检查、受管权限检查、七条存储测试和面板模拟点击共四类检查均通过。未创建操作系统授权。
