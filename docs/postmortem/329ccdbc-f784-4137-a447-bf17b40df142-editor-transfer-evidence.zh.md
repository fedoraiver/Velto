# 本机编辑器检查可能被误认为跨端通过

[English](329ccdbc-f784-4137-a447-bf17b40df142-editor-transfer-evidence.md) | 中文

没有收到对端工程包时，编辑器检查也会显示通过，单独的包文件还缺少来源构建信息。现在明确区分本机运行，将工程包摘要与对端批次、版本、构建信息及可执行文件摘要关联，每次只报告一个传输方向。

[`editor_parity_tests.py`](../../tools/editor_parity_tests.py) · [`test_editor_parity.py`](../../tools/test_editor_parity.py)

两项 `TransferTests` 样例均通过，包括内容损坏和报告不匹配。记录没有签名。未运行实际编辑器或进行双向交换。

另见[同一版本的两次构建可能来自不同轮次](68861784-1f84-4e04-963a-dd8492b85509-parity-report-batch.zh.md)。
