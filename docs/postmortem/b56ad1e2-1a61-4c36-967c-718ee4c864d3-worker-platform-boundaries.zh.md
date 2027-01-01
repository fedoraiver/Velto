# 共用编辑器路径引入了平台专用的工作进程代码

[English](b56ad1e2-1a61-4c36-967c-718ee4c864d3-worker-platform-boundaries.md) | 中文

## 触发条件与根因

Windows 分支在原本只用于 Windows 的模块中加入进程预热、文件身份固定、隐藏的 CLAP 视图和共享纹理。Apple 芯片分支也为 Cocoa 编译这些模块。自动合并后，macOS 仍会编译 [DX12 读取端](../../ui/src/wrapper/texture/gpu.rs)和 [D3D11 策略](../../engine/src/plugins/host/worker/texture_policy.rs)。即使补上 Windows 依赖，预热的子进程也会在 Mac 父进程传递映射和只读 ARA 描述符之前创建。

## 修复

为工作进程分配资源前，先根据平台选择启动顺序。[Windows](../../engine/src/plugins/host/ipc/prewarm.rs) 可以先准备空子进程，在启动前复核授权。[Mac 启动路径](../../engine/src/plugins/host/ipc.rs)在创建子进程前设置映射和本次文档授权。[Mac 映像检查](../../engine/src/plugins/host/worker/binaries_macos.rs)在加载前后重新核对插件包及其可执行文件。Windows 保留[加载器身份检查](../../engine/src/plugins/host/worker/binaries.rs)。

两端保留 [CPU 图像路径](../../ui/src/wrapper/texture.rs)，仅在 Windows 编译 GPU 交接逻辑。[关闭 Cocoa 编辑器](../../engine/src/plugins/host/worker/cocoa_placement.rs)会销毁视图。再次打开仍需单独获得本机批准，重连后也一样。[音符布局检查](2e217b91-7944-4692-ad78-c560963d9055-note-layout-version.zh.md)适用于两个平台，无法证明[支持 Cocoa 编辑器](d333842f-beb0-401f-a44c-99a427a2ab13-macos-editor-capability.zh.md)。

## 验证与边界

静查已确认平台条件、描述符交接顺序和共用插件链中的两条路径。两端均需对引擎、界面和协议执行离线锁定的测试编译和普通构建。测试用的插件链省略了原生加载器，单独编译它会漏掉仅在生产构建中引入的模块。本次静查未运行工作进程、打开视图、加载桥接库或验证硬件。

首次在 Apple 芯片平台编译合并后的测试目标时，又发现四处条件不一致。[MPE 编码器](../../engine/src/plugins/host/shared.rs)在测试中可见，生产构建的 CLAP 和 VST2 却找不到它。[恢复状态](../../engine/src/plugins/host/clap/state.rs)时尝试丢弃隐藏的 Cocoa 视图，两处[批准流程夹具](../../engine/src/plugins/host/ipc/tests.rs)还初始化了 Windows 专用的预热字段。[启动校验闭包](../../engine/src/plugins/host/mod.rs)仅在 Windows 调用处能推断出错误类型。修复后两个平台的工作进程都编译编码器，只有 Windows 清理隐藏视图和执行预热，共用闭包显式声明错误类型。

修复后，引擎、界面和协议在 Apple 芯片平台上均通过了锁定依赖的离线测试编译和普通构建。逐项运行的 69 个单元测试全部通过，其中包括 [ABI 头部和导出符号检查](../../engine/src/plugins/host/bridge.rs)、[IPC 拒绝旧音符布局](../../engine/src/plugins/host/ipc/tests.rs)和 [CLAP 逐音符表情转换](../../engine/src/plugins/host/clap/tests.rs)。这些检查使用合成数据，未验证 Windows 预热、原生加载和 Cocoa 交互。
