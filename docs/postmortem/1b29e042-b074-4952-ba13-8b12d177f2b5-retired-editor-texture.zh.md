# 首次读取纹理前暂停可能让静态编辑器一直空白

[English](1b29e042-b074-4952-ba13-8b12d177f2b5-retired-editor-texture.md) | 中文

## 触发条件与症状

暂停采集可能在 CPU 收到首帧前停用一张尚未读取的 GPU 纹理。静态厂商视图可能不会再次更新。另有同名变量遮蔽 `current` 导致编译失败，两条策略测试还嵌套在测试构建排除的采集模块中。

## 原因和修复

[读取端](../../ui/src/wrapper/texture/gpu.rs)识别退役时没有可用 CPU 帧的情况。[客户端](../../ui/src/wrapper/texture.rs)取消输入，即使尺寸未变也会绑定新的 CPU 流。保留图像不能接收输入。[采集循环](../../engine/src/plugins/host/worker/capture.rs)区分当前帧和当前流。两种构建都引入[纹理策略](../../engine/src/plugins/host/worker/texture_policy.rs)。

## 验证与边界

邮箱和[无窗界面检查](../../ui/src/wrapper/texture/tests.rs)覆盖未读退役及替换帧。策略检查使用合成描述符和模拟截止时间。未实测适配器、GPU 提交、采集会话或驱动故障。

两条工作进程策略测试均出现在测试清单中并通过。四条邮箱测试和五条桌面共享纹理测试也均通过。
