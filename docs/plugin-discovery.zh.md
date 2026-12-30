# 在 Windows x64 上查找 VST2、VST3 和 CLAP 插件

[English](plugin-discovery.md) | 中文

## 查找处理器

**每次原生扫描都会以你的 Windows 账户权限运行代码。** 在由引擎启动且通过验证的桌面端，查找和扫描插件无需再次确认。批量扫描前请逐一核对模块。每次扫描都在独立进程中运行，可限制崩溃和超时的影响，但扫描进程仍能访问文件和网络。扫描 VST2 时，扫描进程会创建一个实例来识别处理器，随后关闭实例。扫描 VST3 和 CLAP 时则枚举工厂。这些扫描均不会启动音频处理。

1. 在引擎启动的桌面端打开**设置 → 插件**，核对已启用的目录。可以按格式添加目录、禁用某一项、移除自定义目录或恢复初始列表。有权限的桌面端连接后，若列表为空、没有任务或错误且引擎尚未查找过，就会请求一次后台查找。此时须至少启用一个目录，目录列表也须为最新版本且没有未保存的修改。点击**保存目录**、**恢复默认**或**查找插件**也会刷新已启用的目录。查找只读取文件和匹配的缓存条目，不运行插件代码。有权读取插件列表的客户端可看到本机路径。
2. 按名称、厂商、路径或类 ID 搜索。展开模块可核对完整路径、SHA-256 指纹及处理器类 ID。**刷新列表**只读取当前结果，不访问插件文件。
3. 对于 VST2 DLL、CLAP 文件或缺少元数据的 VST3 模块，仅在信任该模块时点击**扫描**。点击**重新扫描**可再次执行原生扫描，包括重试缓存中记录为失败的模块。要扫描多个模块，请先筛选列表并核对待扫描模块。替换或删除文件后，请再次选择**查找插件**。
4. 打开**浏览器 → 插件**，即可[添加乐器或效果器](studio.zh.md)。双击处理器可将其放到选中的轨道上。类型未知时，请选择用途。

## 从目录条目到编辑器

扫描可以识别处理器。具体实例能否运行、是否提供原生界面，要等宿主启动后才能确认。在通过验证的桌面端放置陌生处理器前，请先查看**设置 → 插件**。默认情况下，添加或替换带指纹的目录设备还会请求单独启动实例并打开[插件容器](plugin-wrapper.zh.md)。若想手动执行这两步，请在放置前关闭自动启动。只关闭自动开窗时，工作进程仍可加载代码。

如果目录已列出该类但设备无法启动，请对照目录检查格式、类 ID 和已保存的指纹。重新查找或扫描不会更改工程固定的指纹。请在 `list_plugin_hosts` 中查看对应格式及其诊断。即使查找成功，VST3 [桥接库](plugin-host.zh.md)缺失或不兼容仍会导致托管失败。设备运行后，请先检查 `editor_supported` 再请求原生界面。若宿主报告没有可用的编辑器，请使用**参数**页。

## 批量扫描插件

在**设置 → 插件**中选择**待扫描**，即可查看已有模块 ID 和指纹，但静态查找（`file` 或 `module_info`）未列出处理器类或重复项的文件。元数据出错的模块仍可能待扫描。已有原生扫描结果（`factory` 或 `cache`）的模块不会加入批次。

在经验证的桌面端按路径缩小范围，核对**扫描当前列表中的待扫描模块**按钮上的数量。点击后，本批次将固定为符合筛选条件的所有待扫描模块，包括需要滚动才能看到的条目。更改筛选条件或关闭设置后，扫描仍会继续。桌面端逐个发送 `scan_plugin` 请求，引擎忙时轮询 `list_plugins`。点击**取消扫描**后，桌面端会等待当前扫描结束，不再发出新的扫描请求。

- 展开**扫描失败**可查看路径和错误。模块报错或显示**未找到处理器**时，该项计为失败，扫描继续。即使显示**扫描完成**，也可能有失败项。
- **扫描已停止**表示桌面端无法继续，例如引擎拒绝了请求，或下一个模块已更改。请检查原因，刷新列表并核对剩余模块，再开始下一批扫描。
- 选择**异常项**可查看报错的条目、缺少 ID 或指纹而**无法扫描**的条目，以及扫描后既无处理器也无重复项的条目。同一模块可能同时符合**异常项**和**待扫描**的条件。

## 选择搜索目录

默认情况下，Velto 先检查 `%LOCALAPPDATA%\Programs\Common` 下的用户目录 `VST3` 和 `CLAP`，再检查下列六个系统目录。Windows 的[公用目录](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/Locations+Format/Plugin+Locations.html)可能位于其他位置。对于 [CLAP](https://github.com/free-audio/clap/blob/main/include/clap/entry.h)，Velto 还会检查 `CLAP_PATH` 中用分号分隔的目录。

| 格式 | 常见系统目录（按查找顺序） |
| --- | --- |
| VST3 | `%CommonProgramFiles%\VST3` |
| CLAP | `%CommonProgramFiles%\CLAP` |
| VST2 | `%ProgramFiles(x86)%\VstPlugins`、`%CommonProgramFiles%\VST2`、`%ProgramFiles%\VstPlugins`、`%ProgramFiles%\Steinberg\VstPlugins` |

只要显式指定任一插件目录选项，就会替换本次启动的整份默认列表。启动脚本可用 `-Vst2Dir`、`-Vst3Dir` 或 `-ClapDir`，[引擎启动命令](guide.zh.md)可重复指定 `--vst2-dir`、`--vst3-dir` 或 `--clap-dir`。共用同一目录时，请为每种格式分别指定。相对路径以启动目录为基准。启动参数授权在本次会话中静态查找这些目录。为启动列表保存的选择仅在该列表匹配时生效，与常规偏好分开保存。 启动目录参数仅限普通会话。受管参与者不能列出或刷新插件目录，请在经验证的桌面操作。后台或休眠模式下原生扫描可能返回 `busy`。

## 文件与标识

在 VST2 目录中，Velto 检查独立 `.dll` 文件是否直接导出名为 `VSTPluginMain` 或 `main` 的 x64 代码入口。即使文件位于 `VstPlugins` 下，也会跳过 x86 文件和缺少匹配入口的 DLL。找到入口只能确认候选文件。扫描成功后会列出一个非 shell 处理器，其 `uniqueID` 非零。`cid` 将该值按 32 位无符号整数表示为 8 位大写十六进制数。例如，`ABCD0001` 对应的 `plugin_id` 为 `vst2_ABCD0001`。路径和指纹需另行核对。对于独立的 `.clap` 文件，[工厂扫描](https://github.com/free-audio/clap/blob/main/include/clap/factory/plugin-factory.h)会枚举其描述符。

引擎遍历目录时跳过目录联接（Junction）等重解析点。若搜索根目录本身是链接，或链接条目以 `.dll`、`.vst3` 或 `.clap` 结尾，**异常项**中会显示 `Linked paths are not scanned`，且没有指纹。其他链接（例如指向插件资源目录的联接）不会列出。若要查找链接目录中的插件，请直接添加实际目录。

引擎将每个 `.vst3` 目录视为一个包。它会检查独立文件或 `Name.vst3\Contents\x86_64-win\Name.vst3` 的 x64 DLL 文件头。对于目录包，引擎先从 `Contents\Resources` 读取 [moduleinfo.json](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/VST+Module+Architecture/ModuleInfo-JSON.html)，文件不存在时再查找 `Contents`。缺少元数据的文件仍可扫描。元数据无效时，对应条目会显示诊断信息。

模块的 `id` 标识其规范路径，`fingerprint` 标识二进制文件内容。一个 VST3 或 CLAP 模块可提供多个处理器。VST3 处理器的 `cid` 是以 32 位大写十六进制数表示的 [Windows VST3 UID](https://github.com/steinbergmedia/vst3_public_sdk/blob/master/source/vst/utility/uid.h)。只列出 `Audio Module Class` 条目。对于 CLAP 1.x，`cid` 为区分大小写的原始[描述符 ID](https://github.com/free-audio/clap/blob/main/include/clap/plugin.h)。Velto 接受最多 256 个 UTF-8 字节的非空白 ID，不允许控制字符。同一格式内的类 ID 重复时，优先采用本次扫描结果，其次为缓存结果，最后为元数据。同等优先级按查找目录的先后顺序及目录内的排序决定。其他副本仍列在 `duplicates` 中。

每个类的 `role` 可帮助你选择插槽。VST2 扫描会检查处理器是否为无音频输入的 MIDI 乐器或具有一路立体声输入的效果器。VST3 子类别 `Instrument` 和 CLAP 特征 `instrument` 对应 `instrument`（乐器），VST3 的 `Fx` 和 CLAP 的 `audio-effect` 对应 `effect`（效果器）。VST3 子类别来自模块元数据或扩展工厂，CLAP 特征来自描述符。分类信息缺失或冲突时，扫描器会记录 `unknown`（未知）。读取未标注版本的旧缓存时，如果某个类缺少 `role`，Velto 会保留核验通过的类，并将分类标为 `unknown`。当前缓存格式和公开协议仍要求提供 `role`。分类不能保证运行时兼容。类 ID 不能用来标识工程实例或状态版本。

## 公开操作

GUI、[CLI 和 MCP](guide.zh.md) 共用 `describe` 列出的操作。通过 `list_capabilities.plugin_discovery` 可查看平台支持情况。这些操作不会改变工程版本或撤销历史。

| 操作 | 参数 | 结果 |
| --- | --- | --- |
| `discover_plugins` | 可选 `paths_version` | 开始静态查找，不加载模块。通过身份校验的桌面从设置页发起查找时，会附带当前显示的目录版本。版本不匹配时，查找开始前就返回 `conflict`。 |
| `scan_plugin` | 同一条目的 `id` 和 `fingerprint` | 请求对该模块重新执行原生扫描。引擎和子进程都会在加载前复核二进制文件。 |
| `list_plugins` | 无 | 轮询直至 `busy` 为 false。检查 `discovered`、任务级别的 `error` 以及 `modules` 中的每个条目。 |
| `set_plugin_paths` | `paths_version`、`paths`，可选 `reset`、`discover` | 仅经验证的桌面端可替换本机目录偏好。返回更新后的插件和目录列表。 |

只有经验证的桌面端才能从 `list_plugins` 收到 `search_paths`、`paths_version` 和 `can_discover`。在受管会话中，只有经验证的桌面端可以读取或刷新列表。桌面端读取列表需要全工程的 `plugins` 能力，查找还需要全工程的 `files` 能力。引擎会在每次请求时重新核对权限。

提交当前版本和完整列表，最多 256 行，每行包含 `{format, path, enabled}`。请省略只读的 `source`（`default`、`launch` 或 `custom`）。使用本机盘符根目录下的子目录绝对路径。格式和路径组合不能重复。`paths: []` 会禁用全部目录，重启后仍生效。提交空列表时加上 `reset: true` 可恢复默认列表或启动列表。`discover: true` 会在保存后开始静态查找。收到 `busy` 时请等待任务结束。收到 `conflict` 时请重新加载列表，核对并合并改动后再试。

访问权限取决于请求来源。

- 引擎通过桌面端启动时继承的专用管道验证每次连接，重连时也会重新验证。只有通过该连接直接发出的请求才能免去桌面端的确认步骤。客户端标签、插件列表、工程、布局和嵌套动作都不能授予这项权限。
- 单独启动的 GUI 或 CLI 可在本机弹窗请求本次会话的默认目录访问权限。两者每次原生扫描都需要重新确认。已验证的桌面端直接查找插件不会改变会话授权。对于其他客户端，保存的选择只能缩小原有查找范围。只有桌面端发起的查找才会包含已启用的自定义目录。
- MCP 和普通远程客户端可读取列表，刷新启动时指定或通过会话弹窗授权的目录。即使已获目录访问许可，传入 `paths_version` 也会返回 `forbidden`。省略该字段时，未经授权的查找和所有原生扫描均返回 `denied`。Node 客户端可用 `listPlugins()` 读取结果。获得 `plugins.read` 权限的脚本会收到只读快照 `ctx.plugins`。

任务运行期间，响应包含 `busy: true` 和空的 `modules` 数组。此时启动第二个任务会返回 `busy`。不支持的平台返回 `unsupported`，已获授权的请求若使用未知或过期的扫描参数则返回 `invalid`。

每个条目包含 `format`（`vst2`、`vst3` 或 `clap`）、`path`、`id`、`fingerprint`、`source`（`file`、`module_info`、`factory` 或 `cache`）、`classes`（`cid`、`plugin_id`、`name`、`vendor`、`role`）、`duplicates` 和 `error`。二进制文件不可用时，指纹为 null。崩溃或超过 10 秒的时限只影响当前扫描条目。静态查找最多检查 100,000 个路径、8,192 个模块和 16,384 条类记录。每个模块最多允许 4,096 个类和 4 MiB 的元数据。

引擎在当前设置文件旁缓存三种格式的扫描结果和失败记录。例如，`settings.json` 对应的缓存目录为 `settings.vst3-cache-v1`。缓存版本独立于 Velto 的构建号。更新后请沿用同一个设置文件路径。例如，使用 `-Settings C:\Music\Studio.json` 时，缓存目录为 `C:\Music\Studio.vst3-cache-v1`。刷新时，引擎逐个核对模块格式、规范路径 ID 和二进制文件指纹。替换一个模块不会影响其他模块的缓存。没有可用处理器类信息的文件可能需要手动扫描。

无桌面端时，只有在启动时显式指定插件目录，且当前设置已有缓存目录的情况下，引擎才会自动恢复列表。查找会跳过已禁用的目录，也不会加入桌面端的自定义目录。

如果工厂声明其类可丢弃，引擎只在请求时枚举这些类，且不会缓存结果。要清空缓存，请关闭引擎并删除对应的缓存目录。
