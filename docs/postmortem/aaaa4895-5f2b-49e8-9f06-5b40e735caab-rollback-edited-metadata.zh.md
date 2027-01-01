# 回滚失败时可能误删后续编辑引用的素材

[English](aaaa4895-5f2b-49e8-9f06-5b40e735caab-rollback-edited-metadata.md) | 中文

## 现象和原因

草稿新增了一个素材文件。Velto 写入工作区文本后，另一写入方只改了标题。发布随后失败，外层工程包尚未改变。回滚保留了新标题和原文本备份，却删掉了改名后的工程仍在引用的素材。

[回滚逻辑](../../engine/src/package_workspace/draft/publish.rs)曾根据摘要是否相同决定要不要保留依赖。摘要不同只能说明字节变了，无法判断新文本还引用哪些成员。

## 修复和验证

Velto 按相反顺序撤销本轮写入。若无法撤销对工程文本、链接清单或资源清单的写入，就保留更早写入的内容和可用备份。后续编辑无法读取或语法无效时也按此处理。没有并发干扰时，普通失败仍会移除新增成员。恢复归属移交时撤下的旧清单是单独的步骤。若该步骤失败，Velto 会报告错误并继续尝试回滚。清单归属变更是另一个问题，见[保存工程 ID 阻塞草稿恢复和工程包保存](9913a464-98b6-41e0-878f-526a7a60c2a9-resource-manifest-identity.zh.md)。

修复前，Windows 上的[并发改标题测试](../../engine/src/package_workspace/draft/publish/tests.rs)复现了成员丢失。修复后，`later_title_edit_keeps_the_new_member_and_the_original_preimage` 核对了未变的工程包字节、原文本备份、新标题和素材，还重新打开了已保存版本，单独核对了恢复候选。[提交失败测试](../../engine/src/package_workspace/draft/tests.rs)覆盖了无效的后续编辑和没有干扰的回滚。两项测试均使用临时文件，结果通过。

这些检查覆盖了明确返回错误的情况。成员写入与元数据写入之间进程突然退出、断电和直连保存期间的并发修改仍待验证。
