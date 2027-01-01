# 区分大小写的卷拒绝不同的工程名

[English](ba47a28a-40de-430b-ab4b-41076f8f1a6f-case-sensitive-project-creation.md) | 中文

管理器忽略了大小写，把同一目录下两个不同的名称视为相同。现在先比较已有文件的身份，包括硬链接。对已登记但文件缺失的路径，在明确区分大小写的 Mac 卷中精确匹配。若无法查询卷属性，则拒绝存在歧义的创建请求。

[`manager.rs`](../../manager/src/manager.rs) · [`manager.rs`](../../local/src/manager.rs) · [`tests.rs`](../../manager/src/manager/tests.rs)

`macos_creation_respects_the_volume_and_existing_object_identity` 使用模拟卷规则通过。未更改用户卷或运行实际管理器。
