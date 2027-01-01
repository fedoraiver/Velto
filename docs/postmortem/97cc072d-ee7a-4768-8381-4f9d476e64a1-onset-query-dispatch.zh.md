# 起音检测缺少经过授权的客户端调用路径

[English](97cc072d-ee7a-4768-8381-4f9d476e64a1-onset-query-dispatch.md) | 中文

## 触发条件与根因

集成审查发现已有[分页读取逻辑](../../engine/src/session/media/transients.rs)和编排菜单，但命令目录里没有 `read_media_transients`。桌面端定义了回包事件，却缺少对应的处理分支。客户端无法发现该操作，也无法完成预览。只注册命令仍会遗漏脚本和托管访问的权限检查。

## 修正

[命令](../../engine/src/api.rs)和[会话分派](../../engine/src/session.rs)与[脚本读取](../../engine/src/automation/events.rs)共用同一类型的查询。[托管桌面权限检查](../../engine/src/session/participants/local.rs)要求每页都具有全项目 `files` 权限。脚本上下文仅在同时具备 `project.read`、`media.read` 和 `files.read` 时提供已准备素材的代次。[注册的操作](../../engine/src/automation/registry.rs)另需 `actions.invoke`，不产生撤销步骤。[桌面端](../../ui/src/main.rs)通过专用事件请求并接收各页。

## 验证与边界

[脚本权限组合](../../engine/src/automation/media_tests.rs)、[托管访问检查](../../engine/src/session/participants/tests.rs)以及[陈旧和未准备请求](../../engine/src/session/media/transients/tests.rs)均已用纯元数据逐项验证通过。覆盖目录、逐一缺权、轨道范围、操作限制和源分析前的拒绝路径。未运行外部客户端、脚本工作进程、素材解码或已准备音频的分析。权限变化后的结果有效期见[陈旧的起音标记](fcffc1b8-fe77-4215-b5e1-b456b4b056ca-stale-onset-markers.zh.md)。
