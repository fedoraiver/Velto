# RC-20 在 VST3 启动时报告二进制文件位置错误

[English](17f282ea-1cea-45cb-bd68-f08d1066c32a-vst3-loader-path.md) | 中文

## 触发条件与根因

在 Windows 上两次启动 RC-20 Retro Color v2 VST3，均在 120 秒后超时。`[lua main] Wrong binary location` 对话框显示运行目录为 `\\?\C:\Program Files\Common Files\VST3\`，安装程序预期的目录为 `C:\Program Files\Common Files\VST3\`。

[插件发现](../../engine/src/plugins/discovery.rs)会规范化模块路径。[工作进程](../../engine/src/plugins/host/worker/rack.rs)通过[原生接口](../../engine/src/plugins/host/native.rs)将已锁定的二进制文件路径传给 [Device::load](../../engine/src/plugins/host/native/bridge.cpp)。桥接层将原样路径前缀一并传给了 `Module::create`。在 Windows 上，VST3 SDK 的 `loadAsDll` 会沿用这一写法调用 `LoadLibraryW`，因此插件也能看到该前缀。

## 修正与验证

仅在 Windows 上调用 `Module::create` 时使用[加载路径检查](../../engine/src/plugins/host/native/loader_path.h)。DOS 写法必须是固定磁盘上的盘符绝对路径，长度按 UTF-16 代码单元计算须小于 `MAX_PATH`，且解析后与原始路径逐字一致。两个已打开的句柄都必须指向仅有一个链接的普通文件，卷序列号和 128 位文件 ID 必须分别相同且均非零。任何一项无法确认时都保留原始输入，包括其他命名空间、别名、数据流以及以点或空格结尾的路径分量。

工程和插件目录条目中的路径及指纹保持不变。[工作进程](../../engine/src/plugins/host/worker/binaries.rs)继续持有文件锁和目录锁，并用原始路径核验已加载的模块。界面的显示规则另见 [Windows 工程路径显示了扩展长度前缀](63c8e0fc-302f-4878-a537-3065d3e7b453-windows-path-display.zh.md)。

在集成提交 `fea694e1` 上，[velto_vst3_loader_path_test](../../engine/src/plugins/host/native/loader_path_test.cpp) 以 Windows x64 MSVC Release 配置构建并运行，退出码为 0。测试覆盖路径规则、文件标识不匹配、已锁定测试程序的两种路径写法，以及用扩展路径查回已加载的 DLL。

沿用 `615610bf` 的 Rust 引擎并重建桥接库后，首轮复验 RC-20 用例 `case0136` 时未打开编辑器，全程耗时 14.72 秒。实测覆盖 MCP 置入、CLI 许可、加载、延后通过 MCP 复查状态、停止和移除。插件的安装目录未变，原路径身份核验通过，停止请求未报错。

第二轮沿用同一桥接库，MCP 返回 `opened`，确认 RC-20 编辑器已打开。10 秒后宿主仍在运行。停止请求返回 I/O 超时，后续设备移除成功。停止请求超时的原因、厂商内部的路径比较逻辑及其他插件的兼容性仍待验证。
