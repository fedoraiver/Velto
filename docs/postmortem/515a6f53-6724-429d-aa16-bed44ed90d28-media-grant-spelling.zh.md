# 去除授权目录名末尾的空格会指向其他目录

[English](515a6f53-6724-429d-aa16-bed44ed90d28-media-grant-spelling.md) | 中文

选择器返回的目录名末尾带空格，字段显示正确，但发送时逐行去除空格会改变目录。现在逐字保留非空行，添加前拒绝含换行的选择器结果，避免将一次选择拆成多个授权。

[`project_open.rs`](../../ui/src/workbench/project_open.rs)

`macos_grants_preserve_spaces_and_reject_multiline_picker_results` 已核对绘制文本和请求 JSON。未打开原生选择器。
