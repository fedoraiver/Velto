# 修改功能的路径

[English](CONVENTIONS.md) | 中文

[文档首页](../README.zh.md) · [模块地图](STRUCTURE.zh.md) · [开发约定](../../AGENTS.zh.md)

修改代码、依赖或构建配置前，先[搜索开放和已关闭的 Issue](../issue-tracker.zh.md)。已关闭的 Issue 仅供查阅。

## 新增一项工程操作

以 `set_tempo` 为例。它在 Rust 里的枚举变体是 `SetTempo`，参数是 `revision` 和 `tempo`，对外名称由 Serde 按 `snake_case` 转换。新增操作可以沿这条路径阅读和修改。

1. 在 [Command](../../engine/src/api.rs) 上定义枚举变体和有类型的字段。用 `#[schemars(description = "...")]` 提供英文说明。`describe` 从参数定义中取出 `op` 标签作为工具名。
2. 在 [Session::execute](../../engine/src/session.rs) 实现操作。写工程时先调用 `check`，版本过期或读取失败时拒绝写入。`set_tempo` 和 `set_track` 还要求原文有效。原文有语法错误时，仍要允许用 `apply` 和 `replace` 修复。将候选文本交给 `save` 校验，最后核对磁盘原文再替换文件。选区和播放控制的变化属于会话状态。
3. [操作面板](../../ui/src/editor.rs)和 [MCP 桥接](../../cli/src/mcp.rs)读取操作清单。如果必填字段需要有意义的初值，可调整 `template`。专用按钮也发送同一命令。若新返回字段属于各客户端共享的类型化快照，就把它加入[协议类型](../../protocol/src/lib.rs)。
4. 检查两种语言、缺少或多传参数、成功执行以及失败时文件是否保持原样。更新两种语言的[操作手册](../guide.zh.md)，再运行[跨客户端测试](TESTING.zh.md)。

## 其他改动该落在哪个文件

| 改动 | 从哪里开始 | 还要检查什么 |
| --- | --- | --- |
| 工程语法或新的音型属性 | [format.rs](../../engine/src/format.rs) | 检查诊断行号、前向引用、重复和展开后的限制。更新两种语言的用户手册。检查 [Sketch 出厂工程包](../../assets/templates/Sketch.veltopack)内的原文，如果示例涉及这条规则，请同步更新出厂包。不要改动用户的可编辑副本。 |
| 工程路径与新建操作 | [Manager](../../manager/src/manager.rs)、[工作副本](../../engine/src/package_workspace.rs) | 所有外部入口只接受 `.veltopack`。测试能否拒绝裸原文文件、私有工作目录内的路径、目录以及覆盖已有文件的新建请求。 |
| 局部文本编辑 | [edit.rs](../../engine/src/edit.rs) | 保留注释、无关轨道和换行符。修改后的整份文本仍要通过解析器。 |
| 新的本机偏好 | [settings.rs](../../engine/src/settings.rs) | 保留未知 JSON 字段，拒绝基于过期内容的写入。检查加载、外部修改和[设置窗口](../../ui/src/preferences.rs)。保持工程撤销历史独立。 |
| 新音色或混音行为 | [audio.rs](../../engine/src/audio.rs) | 检查播放与导出共用的[音频图](../../engine/src/audio/graph.rs)。在控制线程上分配内存和排序。限制回调工作量，避免在回调内读写文件、发起网络请求、分配堆内存或阻塞等待。 |
| 新的时间线交互 | [arrangement.rs](../../ui/src/arrangement.rs) | 同时检查工程相对拍位与片段相对拍位。把命令返回给窗口提交。 |

## 命名、导入与格式化

Rust 模块和函数使用 `snake_case`，类型和枚举变体使用 `UpperCamelCase`，常量使用 `UPPER_SNAKE_CASE`。例如，`MAX_VOICES` 限制同时发声的声部数量。可见性由 Rust 的 `pub` 和 `pub(crate)` 控制。包内导入使用 `crate::` 或 `super::`，引擎将 `velto_protocol` 别名设为 `model`。

用 `cargo fmt --all --check` 检查格式。工作区没有自定义 rustfmt 或 Clippy 配置。详细文档放在 `docs/`，可执行脚本放在 `tools/`。脚本根据自身位置定位仓库根目录，用户输入的相对路径从调用目录解析。

## 错误处理与回归测试

- [会话分发](../../engine/src/session.rs)将 `Outcome` 转为 JSON。保持机器可读的错误码稳定，诊断信息用英文。简体中文界面文案存放在[语言资源](../../assets/locales/)中。[命令行](../../cli/src/main.rs)即使遇到参数或传输错误，也将 JSON 响应写到标准输出。MCP 模式下，标准输出专供 JSON-RPC 使用。引擎启动诊断和 MCP 标准输入输出错误写到标准错误流。
- 小范围 Rust 测试放在对应实现旁边的 `#[cfg(test)]` 模块中。[MCP 测试](../../cli/src/mcp.rs)可注入转发闭包。涉及多个真实进程的行为，在 [e2e.py](../../tools/e2e.py) 中补充断言。
