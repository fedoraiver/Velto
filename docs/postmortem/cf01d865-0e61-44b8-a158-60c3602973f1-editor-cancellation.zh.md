# 已取消的外置编辑器可能进入 CLAP 隐藏缓存

[English](cf01d865-0e61-44b8-a158-60c3602973f1-editor-cancellation.md) | 中文

## 触发条件与症状

取消或撤权后，独立窗口仍可能完成创建。正常关闭可以隐藏可复用视图。如果迟到的结果也按正常关闭处理，已取消的视图就可能保留下来。同一实例再次打开窗口时，代次可能不变。

## 原因和修复

[请求所有者](../../engine/src/session/plugin_editor.rs)核对连接、实例、代次、票据类型和值。`external_ticket` 不携带权限。接受放置时票据即失效，包括独立窗口放置。取消后会收完构造回包，对已创建的视图发出[销毁指令](../../engine/src/plugins/host/worker/rack.rs)。正常关闭保留 [CLAP 复用规则](../../engine/src/plugins/host/clap/reuse.rs)。

## 验证与边界

[请求测试](../../engine/src/session/plugin_editor/tests.rs)覆盖错误所有者、票种和代次，批准与构造期间取消，以及同代重开。尚未验证厂商窗口的实际寿命。另见[桌面重连](f3b05d9d-e0fd-413d-9449-5d5b82f01211-editor-reconnect.zh.md)。

两条外置票据用例、四条嵌入票据用例和七条复用策略检查都使用模拟状态并通过。
