# 编辑器观测可能多算启动工作并过早判定可输入

[English](e5926bcd-0ae3-42e2-afe7-330ba458395b-editor-observations.md) | 中文

## 触发条件与症状

用户手动打开窗口时，如果复用了正在后台启动的进程，计时可能误计入后台启动耗时。预先创建进程后再回退到冷启动，也可能产生两条有效的进程记录。上传纹理无法证明桌面已经可以接受输入。

## 原因和修复

[启动队列](../../ui/src/plugin_launch/timeline.rs)记录实际发出启动的请求。[引擎](../../engine/src/session/plugin_editor.rs)关联批准、开窗票据和工作进程序号。[读取工具](../../tools/editor_timeline.py)每次启动最多接受两次进程创建。[最终界面轮次](../../ui/src/wrapper/texture.rs)核对焦点、拖放状态和未被遮挡的指针目标。GPU 交付独立计数，CPU 邮箱上传为零字节，另有四字节采样。

## 验证与边界

[合成记录](../../tools/test_editor_timeline.py)和[无窗输入测试](../../ui/src/wrapper/texture/tests.rs)检查记录关联和输入资格。该指标可能包含等待指针到达的时间。未测量实际启动耗时、屏幕呈现或厂商响应。

八条 Python 用例通过。两条协议检查、后台附着用例和两条桌面观测测试也均通过。
