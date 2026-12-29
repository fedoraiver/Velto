# 在 Windows x64 上查找 VST3 和 CLAP 插件

[English](plugin-discovery.md) | 中文

## 查找处理器

**扫描和重新扫描会以你的 Windows 账户权限运行原生代码。** 如果桌面端由引擎启动且连接已通过验证，点击**查找插件**、**扫描**或**重新扫描**后，默认不会再弹出确认框。请在点击前核对模块。独立扫描进程可限制崩溃和超时的影响，但仍能访问文件和网络。工厂枚举不会创建处理器实例或启动音频。

1. 打开**设置 → 插件**，选择**查找插件**。引擎读取文件和匹配的缓存条目，不运行插件代码。已连接的客户端可以查看结果，包括本机路径。打开工程或插件管理器不会自动查找。
2. 按名称、厂商、路径或类 ID 搜索。展开模块可核对完整路径、SHA-256 指纹及处理器类 ID。**刷新列表**只读取当前结果，不访问插件文件。
3. 对于 CLAP 文件或缺少元数据的 VST3 模块，仅在信任该模块时点击**扫描**。点击**重新扫描**可再次执行工厂扫描。选择**异常项**可查看失败记录。替换或删除文件后，请再次选择**查找插件**。
4. 打开**浏览器 → 插件**，即可[添加乐器或效果器](studio.zh.md)。双击处理器可将其放到选中的轨道上。类型未知时，请选择用途。

## 文件与标识

默认情况下，Velto 依次检查 [Windows 用户和系统目录](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/Locations+Format/Plugin+Locations.html)，通常是 `%LOCALAPPDATA%\Programs\Common\VST3` 和 `%CommonProgramFiles%\VST3`。若只想在指定目录中查找，可在[引擎启动命令](guide.zh.md)末尾加上 `--vst3-dir "D:\My VST3"`。可重复指定多个目录。这些选项会替代默认目录，并授权在本次会话中静态查找这些目录。相对路径以启动目录为基准。

对于 [CLAP](https://github.com/free-audio/clap/blob/main/include/clap/entry.h)，默认还包括与 VST3 同级的 `CLAP` 目录及 `CLAP_PATH` 中用分号分隔的目录。只要显式指定了目录选项，就只按指定的格式和目录组合查找。使用 `--clap-dir "D:\My CLAP"` 指定 CLAP 目录。若共用目录，请为两种格式分别指定。查找时检查独立的 `.clap` 文件。[工厂扫描](https://github.com/free-audio/clap/blob/main/include/clap/factory/plugin-factory.h)会枚举其描述符。

引擎遍历子目录时跳过重解析点，将每个 `.vst3` 目录视为一个包。它会检查独立文件或 `Name.vst3\Contents\x86_64-win\Name.vst3` 的 x64 DLL 文件头。对于目录包，引擎先从 `Contents\Resources` 读取 [moduleinfo.json](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/VST+Module+Architecture/ModuleInfo-JSON.html)，文件不存在时再查找 `Contents`。缺少元数据的文件仍可扫描。元数据无效时，对应条目会显示诊断信息。

模块的 `id` 标识其规范路径，`fingerprint` 标识二进制文件内容。每个模块可提供多个处理器。VST3 处理器的 `cid` 是以 32 位大写十六进制数表示的 [Windows VST3 UID](https://github.com/steinbergmedia/vst3_public_sdk/blob/master/source/vst/utility/uid.h)。只列出 `Audio Module Class` 条目。对于 CLAP 1.x，`cid` 为区分大小写的原始[描述符 ID](https://github.com/free-audio/clap/blob/main/include/clap/plugin.h)。Velto 接受最多 256 个 UTF-8 字节的非空白 ID，不允许控制字符。同一格式内的类 ID 重复时，优先采用本次工厂扫描结果，其次为缓存结果，最后为元数据。同等优先级按查找目录的先后顺序及目录内的排序决定。其他副本仍列在 `duplicates` 中。

每个类的 `role` 可帮助你选择插槽。VST3 子类别 `Instrument` 和 CLAP 特征 `instrument` 对应 `instrument`（乐器），VST3 的 `Fx` 和 CLAP 的 `audio-effect` 对应 `effect`（效果器）。VST3 子类别来自模块元数据或扩展工厂，CLAP 特征来自描述符。信息缺失或冲突时返回 `unknown`（未知），旧缓存没有分类时也一样。分类不能保证运行时兼容。类 ID 不能用来标识工程实例或状态版本。

## 公开操作

GUI、[CLI 和 MCP](guide.zh.md) 共用 `describe` 列出的操作。通过 `list_capabilities.plugin_discovery` 可查看平台支持情况。这些操作不会改变工程版本或撤销历史。

| 操作 | 参数 | 结果 |
| --- | --- | --- |
| `discover_plugins` | 无 | 启动静态刷新。引擎读取文件并复用匹配的缓存条目，不加载模块。 |
| `scan_plugin` | 同一条目的 `id` 和 `fingerprint` | 请求执行一次新的[工厂枚举](https://github.com/steinbergmedia/vst3_pluginterfaces/blob/master/base/ipluginbase.h)。引擎和子进程都会在加载前复核二进制文件。 |
| `list_plugins` | 无 | 轮询直至 `busy` 为 false。检查 `discovered`、任务级别的 `error` 以及 `modules` 中的每个条目。 |

访问权限取决于请求来源。

- 引擎通过桌面端启动时继承的专用管道验证每次连接，重连时也会重新验证。只有通过该连接直接发出的请求才能免去桌面端的确认步骤。客户端标签、插件列表、工程、布局和嵌套动作都不能授予这项权限。
- 单独启动的 GUI 或 CLI 可在本机弹窗请求本次会话的默认目录访问权限。两者每次扫描工厂都需要重新确认。已验证的桌面端直接查找插件不会改变会话授权。
- MCP 和普通远程客户端可读取列表，刷新启动时指定或通过会话弹窗授权的目录。其他查找请求和所有工厂扫描请求均返回 `denied`。Node 客户端可用 `listPlugins()` 读取结果。获得 `plugins.read` 权限的脚本会收到只读快照 `ctx.plugins`。

任务运行期间，响应包含 `busy: true` 和空的 `modules` 数组。此时启动第二个任务会返回 `busy`。不支持的平台返回 `unsupported`，已获授权的请求若使用未知或过期的扫描参数则返回 `invalid`。

每个条目包含 `format`（`vst3` 或 `clap`）、`path`、`id`、`fingerprint`、`source`（`file`、`module_info`、`factory` 或 `cache`）、`classes`（`cid`、`plugin_id`、`name`、`vendor`、`role`）、`duplicates` 和 `error`。二进制文件不可用时，指纹为 null。崩溃或超过 10 秒的时限只影响当前扫描条目。静态查找最多检查 100,000 个路径、8,192 个模块和 16,384 条类记录。每个模块最多允许 4,096 个类和 4 MiB 的元数据。

引擎在当前设置文件旁缓存两种格式的工厂结果和失败记录。例如，`settings.json` 对应的缓存目录为 `settings.vst3-cache-v1`。刷新时，引擎会核对路径和二进制文件指纹后再复用结果。如果工厂声明其类可丢弃，引擎只在请求时枚举这些类，且不会缓存结果。要清空缓存，请关闭引擎并删除对应的缓存目录。
