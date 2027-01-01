# 单个缺失链接的多个 ID 耗尽搜索名额

[English](d460c4fc-efc7-48ea-984f-aeba928ecfef-relink-shared-members.md) | 中文

## 触发条件与原因

一个缺失的工程包成员可能被超过 128 个素材 ID 引用。归并前按行计数会拒绝整次预览。若将这些行拆开，又可能只选择共享链接的部分引用，或漏掉受 ARA 绑定保护的引用。

## 修正

[构造预览](../../engine/src/session/media/relink.rs)时，每个包内路径只占一个名额，仍保留各 ID 和片段数。ARA 保护覆盖整个成员。[确认](../../engine/src/session/media/relink/publication.rs)时要求所有 ID 选择同一候选，只发布一个链接。普通引用仍单独计数。

## 验证与限制

[共享成员测试](../../engine/src/session/media/relink/tests.rs)覆盖 130 个 ID、部分选择、ARA 保护、单个候选和撤销。[无窗面板测试](../../ui/src/media/relink/tests.rs)选定一个候选后，核对请求包含两个 ID 且不含候选路径。上述检查在 macOS arm64 上通过。尚未验证满规模工程和真实 ARA 宿主。
