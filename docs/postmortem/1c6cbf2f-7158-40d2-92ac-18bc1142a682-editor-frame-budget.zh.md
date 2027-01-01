# 切换标签可能耗尽编辑器的帧额度

[English](1c6cbf2f-7158-40d2-92ac-18bc1142a682-editor-frame-budget.md) | 中文

## 触发条件与原因

保留三个 4096 × 4096 的编辑器画面，将第四个从标签 `z` 切换到标签 `a`。每个 BGRA 画面占用 64 MiB，四个画面刚好用满桌面端的 256 MiB 额度。[插件容器](../../ui/src/wrapper.rs)原先按实例 ID 顺序逐个处理视图。轮到 `a` 申请第五个帧槽时，`z` 的帧槽还没释放。分配失败，插件容器切换到独立窗口模式。

[共享内存通道](../../local/src/editor.rs)原先也会先打开映射，再预留桌面端的字节额度。即使请求超出额度，也可能临时多分配一个映射。

## 修正

布局结束时先释放所有视图中过期的流，再分配替代流。保留不受影响的流及其输入状态。打开映射前先预留像素数据的字节额度。打开映射或创建映射视图失败时，只归还本次预留的额度。先解除桌面端的视图映射并关闭其句柄，再归还额度。工作进程此时仍可能持有引用。另见[编辑器流的生命周期](6f054e3e-03e3-45be-9cc9-ac23a3ea7859-editor-stream-lifetime.zh.md)。

## 验证与局限

在 Windows x64 上，[标签切换测试](../../ui/src/wrapper/texture/lifetimes.rs)在修正前切到 `a` 时失败，修正后两个方向均通过。其他并行测试会使用同一进程的额度，因此要单独运行用满额度的测试。

```powershell
cargo test --locked -p velto-ui --bin velto-gui -- wrapper::texture::lifetimes::texture_lifetime_full_budget_tab_switch_is_independent_of_id_order --exact --ignored
```

小画面测试在 64 轮布局中交替显示两个标签，核对另外三个流的标识始终不变。共享内存测试使用独立计数器检查预留顺序和失败路径。这些测试使用合成数据。额度只计算桌面端帧槽的像素数据。实际显存用量和厂商窗口行为仍未测量。
