# 撤销轨道版本改动可能移动另一个窗口的选区

[English](d2b7a7f1-7b9f-40d5-8f06-1f96a9476b89-track-version-focus.md) | 中文

## 触发条件和原因

同一 Actor 建立两条托管连接。在第一个窗口复制版本，在第二个窗口选中另一轨道的片段并执行撤销。原来的焦点检查只比对历史步骤中的 Actor，因此第二个窗口可能跳到第一个窗口选中的片段。重新连接后也可能继承旧选区，因为连接编号可以复用。

## 修复

[参与者登记](../../engine/src/session/participants.rs)在每次绑定时分配新的客户端 ID。[版本历史](../../engine/src/session/track_versions.rs)在撤销或重做成功后先核对这个 ID，再按放置 UID 恢复焦点。[历史步骤](../../engine/src/session/history.rs)写入持久化草稿时会略过这些仅属于本次连接的状态。[客户端上下文](../../engine/src/session/client_context.rs)按托管连接保存各版本的选区，断线时清除。[事务暂存](../../engine/src/transaction.rs)在托管会话中忽略共享选区提示，并保留同一批次后续编辑选中的片段。直连客户端仍然共享选区。

[轨头在切换成功前保留音符选区](f9c999c0-4fcf-468e-aa82-f3171487ec21-version-header-note-selection.zh.md)。恢复焦点只查找当前片段。[保留非当前版本的引用](./10d50927-9099-406d-b8cc-1c06e0ce5b74-inactive-version-references.zh.md)需要更大的查找范围。另见[跟随其他 Actor 的选区](./fe41c10f-83b4-4f55-afdb-466a81439725-following-private-windows.zh.md)。

## 验证和边界

[托管回归](../../engine/src/session/participants/track_versions.rs)覆盖另一端撤销和重做、原连接操作以及复用原连接编号重新绑定。[直连测试](../../engine/src/session/track_versions/tests.rs)覆盖放置 UID、源码冲突和重新打开。两个托管焦点用例和直连检查均通过，覆盖切换后复制以及复制后改名。尚未验证真实套接字、认证会话和原生窗口。
