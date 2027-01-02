# VST2 扫描超时后难以定位卡住的清理步骤

[English](d779058e-4fb5-48fb-be5d-15f909fcf6aa-vst2-scan-teardown.md) | 中文

## 触发条件与证据

一次 Windows 实测中，64 个 VST2 模块有 62 个加载成功。`FL Studio VSTi (Multi).dll` 和 `FL Studio VSTi.dll` 分别在 30,096 和 33,457 毫秒后扫描超时。两条记录的阶段均为 `unloading`，各有一个类，均声明零个输入，输出分别为 32 和 2 个。随后请求启动宿主时收到 `Discover the pinned plugin processor first`。

在 `a1cf89c4` 中，[VST2 扫描器](../../engine/src/plugins/host/vst2/mod.rs)在实例收到 `effClose` 前就报告了 `unloading`。该阶段还涵盖[释放动态库](../../engine/src/plugins/library.rs)、写出最终回复和进程退出。在 Windows 上，[父进程](../../engine/src/plugins/probe.rs)等子进程结束后才读取回复文件。旧记录无法确定卡在哪次调用。[宿主](../../engine/src/plugins/host/mod.rs)在启动工作进程前正确排除了两个扫描失败的模块。

## 修复

类检查成功后，在 `effClose` 前报告 `closing`，调用返回时报告 `unloading`，组件及其持有的动态库引用释放后报告 `finalizing`。[解码器](../../engine/src/plugins/diagnostics.rs)在 `finalizing` 之后读到以换行符结尾的回复时记录 `exiting`。只有父进程能确认这个阶段。扫描进程仍只关闭实例一次，释放动态库时负责回调的宿主对象仍然有效。

原先的轮询循环还会在检查时限之前接受零退出码。如今如果首次观测到正常退出时已经达到或超过时限，就判为超时。这个竞争条件无法解释已记录的两次超时。崩溃仍按崩溃处理。只有在时限内确认正常退出，并收到完整且通过验证的回复，宿主才能使用新扫描到的 VST2 标识。原有的[扫描时限与取消规则](4a4aa743-7c35-410b-953a-637a0525d361-native-scan-deadlines.zh.md)仍然适用。

## 验证与局限

静态检查确认了标记顺序和宿主的错误检查。[宿主回归用例](../../engine/src/plugins/host/tests.rs)使用两组声道数和耗时，覆盖完整回复后超时或崩溃、提前回复、缺少结束换行符以及时限内成功等情况。[界面测试](../../ui/src/plugins/scan/tests.rs)检查四个阶段的中英文标签。

在 Windows 上复测 `2da244ff` 时，MCP 列出了缓存中的两条 `timeout` 记录。CLI 分别为两个 DLL 发起[重新扫描](../plugin-discovery.zh.md)请求，逐一获得本地许可。两次扫描均到达 `complete` 阶段，各返回一个类。

| 模块 | 耗时（毫秒） | 重试时限（毫秒） |
| --- | ---: | ---: |
| `FL Studio VSTi.dll` | 40,472 | 60,000 |
| `FL Studio VSTi (Multi).dll` | 6,174 | 60,000 |

MCP 按各自原始记录中的精确类 ID 和指纹置入设备。通过 CLI 获得一次性许可后，两个插件均原生加载成功。MCP 复查确认两个实例均在运行。随后两个宿主均成功停止，两个设备也都已移除。本次未测试音频或编辑器。

在 macOS 上，同一版本使用锁定的依赖离线构建成功，两个二进制目标的测试均编译成功。两项清理阶段测试和全部八项[扫描报告测试](../../engine/src/plugins/tests/scan_reports.rs)均通过。macOS 验证未使用真实插件。

重试时只有标准版 DLL 的耗时超过首次扫描的 30 秒时限。两次原始超时的具体原因仍然未知。如果扫描再次卡住，应在时限到达前采集扫描线程的调用栈并记录最后报告的阶段。
