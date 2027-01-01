# Apple 芯片 Mac 上的 ARA 片段文档

[English](macos-ara.md) | 中文

**当前构建禁用 ARA。** [宿主](../engine/src/plugins/host/ara.rs)和子进程共用 [VST3 编辑器检查](../engine/src/plugins/host/mod.rs)。ABI 9 的无界面桥也能提供相同的编辑器符号，因此 `macos_editor_ready()` 返回 `false`。在验证 VST3 原生视图和本机授权前，CLAP 与 VST2 的 [Cocoa 编辑器](macos-plugin-editor.zh.md)即使可用，也不会开放 ARA。

## 桌面界面显示的内容

在兼容的媒体片段菜单中选择 **ARA 编辑器…** 即可查看状态。缺少前置条件时，`list_ara_editors` 会返回原因和空候选列表。[片段面板](../ui/src/wrapper/ara/controls.rs)仍允许旁通已有绑定，或经确认后移除绑定。旁通会保留已保存的编辑。移除会解除这些编辑与当前片段实例的关联。两项操作都记入现有工程历史。

条件具备后，选择器使用当前 VST3 目录。标为 **ARA 支持待核实** 的候选插件仍须通过工厂与角色检查。首次打开时指定模块和类，后续打开使用片段 UID 和已保存的绑定。二进制文件发生变化时，指纹检查会失败。

## 前置条件与授权

[桥接库检查](../engine/src/plugins/host/bridge.rs)读取引擎旁 `velto_vst3.dylib` 的 arm64 映像，检查过程中不会加载它。同一映像必须直接导出 API、ABI 9 标记、编辑器窗口与缩放函数，以及 `velto_vst3_ara_probe_v1`、`velto_vst3_ara_create_v1` 和 `velto_vst3_ara_archive_v1`。[构建可选桥接功能](../engine/src/plugins/host/native/CMakeLists.txt)需要 VST3 SDK 和 ARA 2 头文件。普通桥接库即使无法打开视图，也可能提供编辑器符号。

请仅授权受信任的代码。工作进程以你的 macOS 账户权限运行。一次运行授权允许插件读取**完整源素材**的只读副本，包括片段范围外的内容。打开视图须在本机另行确认。插件目录条目、工程文本和普通插入效果器的运行授权都不能授予上述权限。[会话](../engine/src/session/ara/open.rs)在提交新绑定前会再次检查工程、修订号、源素材和目标插件。

## 源素材、保存状态与播放

[源素材传递代码](../engine/src/audio/media/ara/macos.rs)单独打开只读文件描述符，并在写入数据前移除临时文件名。父进程只能向一个子进程传递一次快照。子进程接收前会检查自身进程 ID、描述符、文件标识、布局和索引。每次读取时还会核对请求的数据块。处于准备、运行和退出阶段的工作进程共用 8 GiB 和 256 个快照文件的限额。

**保存 ARA 编辑** 会生成一份不超过 64 MiB 的不可变[文档](../engine/src/session/ara/document.rs)。`VELTARA1` 分开存放 ARA 归档、VST3 组件状态流和控制器状态流。恢复时校验源素材和配套插件的标识、长度与摘要。桥接库先绑定文档，再应用配套插件状态。复制后的片段实例可沿用已保存的源素材并使用新的修改 ID。

如果没有获准的工作进程，Velto 就无法预览已启用 ARA 的片段，也不会播放该片段的干声。[离线导出](../engine/src/audio/ara/offline.rs)要求可听的 ARA 片段已有保存的文档，每个输出最多包含一个这样的片段。每次尝试，包括重试，Velto 都会核对分轨、帧范围和已冻结的输入，并重新申请运行授权。离线工作进程拒绝编辑器和保存请求。

## 验证范围

合成文件、协议、临时工程和无窗面板测试覆盖了拒绝路径、描述符传递、归档检查与路由判断。参见[让 ARA 候选列表与实际启动条件保持一致](postmortem/c5d7c8b4-d3d2-4d61-9759-e7483880417a-ara-candidate-availability.zh.md)。SDK 编译、真实插件绑定、原生对话框与视图、播放和离线渲染仍未验证。
