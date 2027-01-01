# 解散 VCA 时误删无关的网络元数据

[English](dbf5354b-1d28-48cf-beaa-77d2b5c625ff-vca-network-marker.md) | 中文

## 触发条件与原因

工程级 `# velto-network` 行可以穿插在 VCA 语句之间。过去从 VCA 头行到结束行删除所有非空代码行时，会一并删除这条独立声明。即使外观类似注释，它仍承载路由身份信息。

## 修正

[VCA 编辑器](../../engine/src/edit/vca.rs)现在仅删除头行、成员语句、自动化点语句和结束行，穿插其间的字节原样保留。[托管历史](../../engine/src/session/changes/rows.rs)用组 ID 标识 VCA，用轨道 ID 标识成员，用参数和点 ID 标识自动化点。未知语句仍按原有保守方式处理。

## 验证

[网络编辑回归](../../engine/src/edit/network/tests.rs)在组内穿插带缩进和行尾空格的声明，采用 CRLF 换行，删除后检查完整文本及解析出的网络，撤销后逐字比对整个文件。[托管编辑检查](../../engine/src/session/changes/tests.rs)独立覆盖行重放和过期冲突。网络声明自身的托管索引由网络模块集成处理。以上检查不涉及宿主处理。

两项 Windows 检查均通过。撤销后的合成文件逐字一致，过期编辑报告冲突，未覆盖之后的增益变化。
