# 管理本地操作扩展包

[English](packages.md) | 中文

使用 Python 3.10 或更高版本运行 [packages.py](../tools/packages.py)。一个包由一份[操作清单](automation.zh.md)及其引用的文件组成。包中可以包含 Python 处理程序和宏，也可以包含同一个 Rust 扩展提供的操作。操作 ID 保持不变，原有的快捷键、菜单和面板可以继续引用它们。

**授权前请检查每个处理程序和宏。** 只有本机操作者可以通过此工具授权。工程、设置和 MCP 请求都不能授予信任。管理工具不会导入或运行包内代码。之后调用 Python 处理程序时，程序拥有你当前操作系统账号的访问权限。清单权限限制的是 SDK 可用的引擎数据和操作。SHA-256 匹配只能确认文件字节与审核时一致，无法证明作者身份。

## 检查临时包

在仓库根目录用 PowerShell 依次运行下面的代码块。示例会创建一个只有一项只读操作的临时包。相对路径从调用者的工作目录解析。请将包存放在工程和待安装包目录之外的专用私有目录中。

```powershell
$tool = '.\tools\packages.py'
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$store = Join-Path $demo 'store'
$incoming = (New-Item -ItemType Directory -Path (Join-Path $demo 'incoming')).FullName
$file = Join-Path $incoming 'trusted.json'
$scriptPath = Join-Path $incoming 'probe.py'
'def run(ctx): return ctx.project.title' | Set-Content -Encoding Ascii -LiteralPath $scriptPath
$action = @{
    id = 'user.probe'
    name = 'Probe'
    description = 'Read the project title'
    when = 'hasProject'
    permissions = @('project.read')
    path = 'probe.py'
    sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $scriptPath).Hash.ToLowerInvariant()
}
@{actions = @($action)} | ConvertTo-Json -Depth 6 | Set-Content -Encoding Ascii -LiteralPath $file
Get-Content -LiteralPath $scriptPath
$review = python -I -S $tool inspect $file | ConvertFrom-Json
$review | ConvertTo-Json -Depth 8
```

`inspect` 会检查清单和每份源文件，不会创建存储目录。请核对源代码、操作 ID、执行条件、权限以及是否向 MCP 公开。顶层 `sha256` 覆盖清单的原始字节，包含各引用文件的摘要。请保留本次审核所得的值。即使只改变换行符，也可能使授权失效。

## 安装与校验

确认信任后再继续。汇总包内所有操作请求的权限，每种权限各传一次 `--allow`。只要有操作将 `expose_to_mcp` 设为 true，就必须传入 `--allow-mcp`，否则必须省略该参数。不请求任何权限的包必须省略 `--allow`，仍需传入 `--approve`。

```powershell
python -I -S $tool --root $store install local.probe 1.0.0 $file --approve $review.sha256 --allow project.read
python -I -S $tool --root $store list
python -I -S $tool --root $store check
```

首次安装会创建存储目录。`list` 列出已安装的包，包括已禁用的包。`check` 核对索引、生成的清单和所有已安装的脚本和二进制文件。命令成功时返回 JSON，失败时向标准错误流输出原因并以非零退出码结束。

如果没有启用任何 Rust 操作，请通过引擎的 `--actions` 或启动脚本的 `-Actions` 显式指定存储目录中的 `trusted.json`。示例中的路径可用 `Join-Path $store 'trusted.json'` 获取。引擎会定期重新加载该文件，清单变化可能导致正在运行的操作任务被取消。管理包不会改变工程修订号、撤销历史或设置。

## 禁用、升级、启用和卸载

禁用会从引擎清单中移除包内操作，并保留其 ID。升级会延续禁用状态。先更改示例的描述，再检查新清单。

```powershell
python -I -S $tool --root $store disable local.probe
$action.description = 'Read the title of the current project'
@{actions = @($action)} | ConvertTo-Json -Depth 6 | Set-Content -Encoding Ascii -LiteralPath $file
$next = python -I -S $tool inspect $file | ConvertFrom-Json
$next | ConvertTo-Json -Depth 8
```

升级和启用都需要重新确认。启用使用已安装的副本。卸载会释放操作 ID，删除其他包不再使用的文件副本。卸载最后一个包后，仍会保留一份有效的空清单。

```powershell
python -I -S $tool --root $store upgrade local.probe 1.1.0 $file --approve $next.sha256 --allow project.read
python -I -S $tool --root $store enable local.probe --approve $next.sha256 --allow project.read
python -I -S $tool --root $store uninstall local.probe
python -I -S $tool --root $store list
```

## 核准 Rust 扩展

每个 Rust 包包含一个非空二进制文件，大小不超过 64 MiB。每个操作都必须申请权限，且同包操作的 `rust` 元数据、相对路径和二进制文件的 `sha256` 必须一致。请使用 ABI 1，包 ID 和版本须与 `rust.id` 和 `rust.version` 完全一致。可参考 [WebAssembly 示例](automation.zh.md)及其[清单模板](../examples/rust-extension/actions.template.json)。同一存储目录中，摘要和运行时都相同的二进制文件只能属于一个包，即使该包已禁用。其他包可以提供 Python 处理程序或宏。

执行 `install` 或 `upgrade` 前，用 `inspect` 审核待安装的包。执行 `enable` 前，用 `list` 审核已安装的包。将审核过的单包记录顶层 `sha256` 传给 `--approve`。按上文确认申请的权限和 MCP 访问。只能传入与该包运行时匹配的选项。

- `wasm`（`.wasm`）是社区扩展的默认方式。它不允许导入或使用 WASI。必须省略下列两个运行时选项。
- `native` 需要 `--allow-native`。Windows x64 使用 `.dll`，搭载 Apple 芯片的 Mac 使用 `.dylib`。动态库在引擎进程内运行，拥有你的账号权限，可能导致引擎崩溃。
- `process`（`.exe`）需要 `--allow-process`。独立程序仍拥有你的账号对文件和网络的访问权限。

只要启用了一项 Rust 操作，引擎就必须获得批准才能加载整份清单，包括其中的 Python 操作和宏。请一起审核**所有已启用的包**。

```powershell
python -I -S $tool --root $store check --show-manifest
```

请核对操作、权限、MCP 公开范围和运行时风险。若同意，请在未占用的非零端口上直接启动本机引擎，传入 `--actions <path-to-trusted.json> --approve-rust-extensions <trusted_sha256>`。路径和摘要分别取自本次检查返回的 `manifest` 和 `trusted_sha256`。

即使只禁用一个包，只要 `trusted.json` 的字节发生变化，旧摘要就无法通过校验。引擎重新加载时只保留内置操作。重启前请重新审核清单。若仍有已启用的 Rust 操作，请使用新摘要，否则省略 Rust 批准选项。

## 限制与恢复

- Python 包和宏包的 ID 最多 64 个字符，以小写英文字母开头。可以使用小写英文字母、数字、下划线和连字符，用点分隔非空片段。版本号每段最多九位。
- Rust 包的 ID 以英文字母或数字开头，可包含英文字母、数字、点、连字符和下划线，总长最多 96 个字符。版本号的每段均须在 32 位无符号整数范围内。所有包都使用无前导零的数字版本号 `主版本.次版本.修订号`，每次升级的版本都必须更高。
- 每个 UTF-8 脚本最多 256 KiB。用相对于清单目录的 `.py` 路径。脚本和二进制文件都用 `/` 分隔路径。文件和目录名可使用英文字母、数字、点、空格、连字符和下划线。工具会拒绝绝对路径、链接、目录联接、上级目录引用、盘符前缀和设备名。只复制清单引用的文件。宏需要 `project.write` 权限。
- 每份输入清单和生成的汇总清单分别最多 512 KiB。所有已安装的包合计最多有 128 个操作，包含已禁用的操作，包记录最多 4 MiB。ID 重复、权限未知、摘要不匹配或托管文件被改动都会阻止更新。
- 工具会锁定存储目录，准备文件副本，复查现有文件，再原子替换清单。如果清单内容不变，则只原子替换对应索引。发布失败时原有选择仍然有效。进程中断、出现清理警告或怀疑文件被篡改时，请停用该目录，在新目录中用已审核的源文件重建。请防止整个存储目录被替换。只有传入 `--approve-rust-extensions` 时，引擎才会用单独批准的摘要核对汇总清单。

## 验证工作流程

测试只使用临时文件。先构建两个可执行文件，测试就会在未占用的本机回环端口上启动独立引擎，使用单独的设置文件验证操作发现和撤销授权。测试不会调用操作或启动播放。

```powershell
cargo build --locked -p velto-engine -p velto
python -m unittest discover -s tools -p test_packages.py -v
python -m unittest discover -s tools -p test_rust_packages.py -v
```
