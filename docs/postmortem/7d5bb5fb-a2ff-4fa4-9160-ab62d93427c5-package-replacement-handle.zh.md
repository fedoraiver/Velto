# Windows 拒绝替换已打开的工程包

[English](7d5bb5fb-a2ff-4fa4-9160-ab62d93427c5-package-replacement-handle.md) | 中文

## 症状与根因

两项工作区测试报拒绝访问。原版本在发布时仍持有读取句柄，即使内容比较成功，Windows 也可能拒绝重命名。

## 修正

[工作区存储](../../engine/src/package_workspace/storage.rs) 在 Windows 记录卷、文件标识与创建时间。回存前重新打开并检查身份和内容，发布前释放句柄。保留工作区独占锁，同字节的替换文件也要拒绝。

## 回归与边界

`c9ce9f7` 后 `package_workspace::tests` 原先失败的两项均通过，覆盖同字节替换和原位修改。使用本地临时文件，未验证网络共享。
