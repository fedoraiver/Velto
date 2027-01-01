# 非当前轨道版本仍然拥有自己的片段

[English](10d50927-9099-406d-b8cc-1c06e0ce5b74-inactive-version-references.md) | 中文

## 触发条件和原因

一条轨道的片段是某个音型、链接媒体、ARA 归档或音符绑定曲线的唯一使用者。切换到空白版本后，如果只遍历当前片段，就会漏掉这些引用。这会使有效的曲线无法解析，让媒体编辑漏检 ARA 绑定，或让清理操作把仍在使用的资源判为未使用。如果编辑时也扩大查找范围，过期选区又可能改写隐藏片段。

## 修复

[解析器](../../engine/src/format/track_versions.rs)先按版本分配已校验的片段，再检查当前冻结布局。[轨道枚举](../../protocol/src/lib.rs)在分配标识、[保留资源](../../engine/src/resource_pool.rs)和检查权限时涵盖当前、冻结和非当前版本的片段。[曲线校验](../../protocol/src/curves.rs)跨版本解析已保存的目标。[版本检查](../../protocol/src/track_versions.rs)拒绝编辑非当前版本的绑定。选区和播放仍只使用当前片段。关于资源标记的单独检查，参见[区分冻结引用](ba52146a-f6fa-408c-aae8-ddad4f131506-frozen-reference-flag.zh.md)。

[复制和删除逻辑](../../engine/src/edit/track_versions/bindings.rs)先建立放置 UID 映射，再重定向副本内部的曲线链接，并拒绝删除仍在使用的驱动曲线。ARA 副本共享归档，修改 ID 各自独立。选区隔离问题另见[按连接恢复版本焦点](./d2b7a7f1-7b9f-40d5-8f06-1f96a9476b89-track-version-focus.zh.md)。

## 验证和边界

[编辑回归](../../engine/src/edit/track_versions/tests.rs)覆盖跨轨移动保留的 UID、前向链接、复制和删除。[链接工程包夹具](../../engine/src/session/track_versions/tests.rs)使用不存在的外部源和不透明的归档字节，检查重新打开后的资源引用者、链接清单和绑定。八项编辑用例和链接包用例均通过，包括拒绝过期片段选择和曲线编辑的检查。尚未验证音频准备、真实 ARA 处理和跨平台组合。
