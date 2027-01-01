# Velto 自动化

[English](automation.md) | 中文

[文档首页](README.zh.md) · [用户手册](guide.zh.md) · [界面导览](studio.zh.md)

每个操作都有稳定的 ID、参数定义和处理程序。同一个操作可以在桌面端或命令行执行。在清单中明确开启 MCP 访问后，用户操作也会出现在 MCP 工具列表中。可以从[示例操作](../examples/actions/humanize_notes.py)开始，它只会修改选中音符的力度。

## 在工程副本上运行示例

**运行前先确认代码可信。** 请一起检查 Python 源码和[清单](../examples/actions/trusted.json)。引擎会启动独立的解释器，并隔离模块导入路径。脚本仍持有当前操作系统账户的权限。清单中的权限控制引擎向 SDK 提供哪些数据、接受哪些操作，无法阻止 Python 代码直接访问本机文件或网络。

1. 安装 Python 3.10 或更高版本，并将其加入 `PATH`。在仓库根目录打开 PowerShell，构建程序，将出厂工程包复制到临时路径。用审阅过的清单和独立设置直接启动引擎。请选择空闲端口，两个终端使用相同的端口号。

```powershell
cargo build --workspace --locked
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\assets\templates\Sketch.veltopack -Destination "$demo.veltopack"
.\target\debug\velto-engine.exe "$demo.veltopack" --desktop --settings "$demo.json" --port 47352 --actions .\examples\actions\trusted.json
```

2. 在钢琴卷帘中选中片段里的音符，按 **Ctrl+Alt+H**。`notesSelected` 条件要求已有音符选区。示例默认最多改变 6 个力度单位，随机种子为 0。新力度在 1 到 127 之间，且与原值不同。一次撤销即可还原整批修改。
3. 如果想脱离界面选区运行，在仓库根目录打开另一个 PowerShell 终端。下面的命令先查看操作定义，查询第一个音符及其工程版本，再显式传入该音符的 ID。请使用同一次查询返回的版本和 ID。

```powershell
$cli = '.\target\debug\velto-cli.exe'
$port = 47352
& $cli --port $port list_actions
'{"id":"user.humanize_notes"}' | & $cli --port $port describe_action -
$query = '{"entity":"notes","fields":["id","track","clip"],"limit":1}'
$page = $query | & $cli --port $port query - | ConvertFrom-Json
if (!$page.ok) { throw $page.error }
$note = $page.result.items[0]
if (!$note) { throw "The project has no notes." }
$request = @{
    id = "user.humanize_notes"
    revision = $page.result.revision
    selection = @{track = $note.track; clip = $note.clip; note_ids = @($note.id)}
    arguments = @{amount = 5; seed = 42}
}
$start = $request | ConvertTo-Json -Depth 6 -Compress | & $cli --port $port execute_action - | ConvertFrom-Json
if (!$start.ok) { throw $start.error }
$job = @{job = $start.result.job} | ConvertTo-Json -Compress
do {
    Start-Sleep -Milliseconds 100
    $reply = $job | & $cli --port $port get_actions_status - | ConvertFrom-Json
    if (!$reply.ok) { throw $reply.error }
    $task = $reply.result.tasks[0]
} while ($task.state -eq "running")
$task | ConvertTo-Json -Depth 6
```

收到任务号表示任务已启动。请查看最终状态、结果、日志和错误。`base_revision` 记录启动时的版本，任务完成后 `revision` 表示当时的工程版本。向 `cancel_action` 传入正在运行的任务号，可以取消任务。如果出现版本冲突，请重新读取选区和版本后再试。编辑会更新工作副本。若要保留修改，请在桌面端选择**文件 → 保存**。回到第一个终端按 Ctrl+C 可以停止示例引擎。

预览脚本时，向 `execute_action` 传入 `preview: true`。受信脚本运行一次，引擎校验其工程编辑，并在已完成任务的 `edits` 中返回这些编辑，不写入文件。预览会拒绝播放控制或界面操作请求，无法阻止 SDK 之外的副作用。若编辑列表非空，将任务的 `revision` 和 `edits` 传给 `preview_transaction` 查看文本，再传给 `transaction` 提交同一批编辑。放弃预览无需撤销。

## 选择要安装的操作

用 `--actions` 指定引擎启动时加载的清单。打开工程不会授权执行其中的脚本。脚本相对路径从清单所在目录解析。一个清单最多包含 128 个用户操作，大小不得超过 512 KiB。

| 字段 | 含义 |
| --- | --- |
| `id`、`name`、`description` | 使用以 `user.` 开头的唯一 ID，最多 96 个字符，只允许 ASCII 字母、数字、点、下划线和连字符。请为用户提供操作名称和说明。 |
| `path`、`sha256` | 提供文件路径，并填写 Python 源码（UTF-8）或 Rust 二进制文件原始字节的 SHA-256 小写摘要。引擎运行经核验的快照。 |
| `rust` | 仅 Rust 动作需要填写包标识 `id`、三段式版本字符串 `version`（如 `"1.0.0"`）、`abi: 1` 和运行时 `runtime`。每个 Rust 动作至少申请一项权限，各项权限不得重复。 |
| `edits` | 定义宏时提供非空的编辑命令列表。Python 和 Rust 处理程序必须完全省略此字段。 |
| `permissions`、`expose_to_mcp` | 只申请需要的权限。MCP 访问默认关闭。示例申请了 `selection.read` 和 `project.write`，并明确开启 MCP 访问。 |
| `when`、`shortcut`、`category` | 设置可用条件、默认快捷键和分组。示例使用 `notesSelected` 和 `Ctrl+Alt+H`。 |
| `inputSchema`、`panel` | 用对象声明命名参数。示例把整数滑块绑定到 `amount`，还接受整数 `seed`。引擎检查必填项、声明的类型、枚举值和数值范围。 |
| `timeout_ms` | 默认 5,000 毫秒。引擎会将设定值限制在 50 至 60,000 毫秒之间。 |

仅更改换行符也会改变脚本摘要。请先审阅更新后的代码，再替换已批准的哈希值。可以在 PowerShell 中运行以下命令查看示例的摘要。

```powershell
(Get-FileHash -Algorithm SHA256 -LiteralPath .\examples\actions\humanize_notes.py).Hash.ToLowerInvariant()
```

## 检查 Rust 动作的批准状态

`path` 使用清单目录下的相对路径，各级之间用 `/` 分隔。选择大小在 1 字节至 64 MiB 之间的常规文件。对于 `.wasm` 文件，将 `rust.runtime` 设为 `wasm`，对于 `.exe` 文件则设为 `process`。使用 `native` 时，Windows x64 需要 `.dll`，搭载 Apple 芯片的 Mac 需要 `.dylib`。同一 `rust.id` 下的所有动作必须使用相同的版本、运行时、路径和二进制文件摘要。一起安装多个包时，请审阅[汇总清单](packages.zh.md)。

在 `list_capabilities` 的 `rust_extensions` 中查看 ABI、批准方式以及能否在进程内调用原生扩展。`list_actions` 和 `describe_action` 会列出 Rust 动作的 `kind: "script"`、处理程序（如 `rust_wasm`）和公开的 `rust` 元数据。引擎不返回文件路径或摘要。每次调用都会重新核验二进制文件，因此文件变更后，即使动作仍在列表中，调用也可能失败。

批准范围覆盖清单的每个字节，包括空白字符和权限声明。重载失败时，请查看 `list_actions` 中的 `error` 和 `catalog`。此时只有内置动作可用，引擎会拒绝旧目录中尚未处理的任务结果。还原已批准的清单和文件后，下次成功重载即可恢复访问。如需保留更改，请审阅文件，更新有变化的文件摘要，再用新的清单摘要重启引擎。如果已移除全部 Rust 动作，启动时请省略 `--approve-rust-extensions`。

## 用一个 Rust 处理函数支持三种运行时

[示例库](../examples/rust-extension/src/lib.rs)使用 [Rust SDK](../sdk/rust/src/lib.rs) 的 `export_extension!(run)` 导出同一个处理函数。WebAssembly 模块和 Windows x64 DLL 都提供 ABI 1 入口。[独立程序](../examples/rust-extension/src/main.rs)通过 `run_process()` 调用同一函数。每个安装包只选择一种运行时。

- 用 `ctx.args::<T>()` 读取参数。示例凭 `project.read` 和 `selection.read` 从按权限筛选的快照中读取标题和选区。若动作还需要事件，请申请 `events.read`。即使有游标，也请处理 `ctx.events()?.page` 为 `None` 的情况。
- 要给轨道改名，请申请 `project.write`，调用 `proposal.transaction(|tx| tx.rename_track(track_id, name))?`，传入稳定的轨道 ID 和非空的单行名称。事务组失败时，SDK 会丢弃这一组的编辑。处理函数返回 `Err` 会丢弃整份提案。
- 一次调用中所有成功的事务组共用同一修订号，合计最多提议 4,096 项编辑。引擎核对权限和修订号后，将接受的编辑合为一步提交，可一次撤销。

## 用 WebAssembly 运行 Rust 动作

1. 审阅[示例动作](../examples/rust-extension/src/lib.rs)及其申请的权限。安装 Rust 的 `wasm32-unknown-unknown` 目标后，运行 `cargo build --locked --release -p velto-extension-example --lib --target wasm32-unknown-unknown`。把 `velto_extension_example.wasm` 和[清单模板](../examples/rust-extension/actions.template.json)的副本放在同一目录。
2. 将模块的 SHA-256 摘要以小写十六进制填入 `sha256`。审阅填好的清单，再单独计算清单原始字节的 SHA-256 摘要。直接启动本机引擎，使用工程副本、独立设置和空闲的非零端口，并传入 `--actions <manifest> --approve-rust-extensions <manifest_sha256>`。任一文件变更后都需重新审阅和批准。
3. 调用 `execute_action`，传入 `id: "user.rust_demo"` 和空对象 `arguments`，读取工程标题和选区。要预览轨道改名，传入 `arguments: {"track":"keys","name":"Rust Keys"}`，将 `keys` 换成实际轨道 ID，并提供当前 `revision` 和 `preview: true`。查看任务完成后返回的 `edits`，确认后用一次可撤销的事务提交。将 `transaction` 返回的新 `revision` 传给 `save_package`，把工作副本写入工程包。

每次调用都会新建一个 [WebAssembly 实例](../engine/src/scripts/rust/wasm.rs)。ABI 1 要求导出 wasm32 的 `memory`、`velto_alloc_v1` 和 `velto_extension_v1`。工作线程拒绝自动启动函数和所有导入项，包括 WASI。模块上限为 64 MiB，请求上限为 32 MiB，回复上限为 1 MiB，线性内存上限为 128 MiB。两次内存分配和动作执行共用 5,000 万个燃料单位。工作线程在执行片段之间检查取消和超时。解析和实例化期间可能要等当前步骤结束才能停止。

## 在 Windows x64 上运行受信任的 Rust DLL

**只加载你愿意授予引擎权限和当前账号权限的 DLL。** 加载时就可能执行原生初始化代码。DLL 故障可能导致引擎退出。预览会检查拟议的编辑，但无法阻止 DLL 访问文件或网络。

1. 审阅同一个[示例](../examples/rust-extension/src/lib.rs)，运行 `cargo build --locked -p velto-extension-example --lib`。把调试构建目录中的 `velto_extension_example.dll` 和一份新的[清单模板](../examples/rust-extension/actions.template.json)副本放在同一目录。
2. 将 `rust.runtime` 设为 `native`，将 `path` 设为 `velto_extension_example.dll`，将 DLL 的 SHA-256 摘要以小写十六进制填入 `sha256`。审阅填好的清单，再单独计算清单的 SHA-256 摘要。通过[本地扩展包](packages.zh.md)安装时，还须传入 `--allow-native`。请审核存储目录中生成的汇总清单，并使用它的摘要启动引擎。
3. 直接启动本机引擎，使用工程副本、独立设置和空闲的非零端口，传入 `--actions <manifest> --approve-rust-extensions <manifest_sha256>`。按上文的方式调用 `user.rust_demo`，读取工程信息并预览轨道改名。

每次调用时，引擎都会重新核对 DLL 摘要，在工作线程中加载[专用副本](../engine/src/scripts/rust/native.rs)。[SDK](../sdk/rust/src/lib.rs) 导出 ABI 1 的同步入口 `velto_extension_v1`。扩展须在返回前完成全部工作，返回后不得保留缓冲区指针。DLL、请求和回复的大小上限依次为 64、32 和 1 MiB。

取消或超时会丢弃结果，已经进入的原生调用仍可能继续执行。调用返回前，引擎会一直持有模块并占用工作线程名额。返回后，引擎释放模块引用并尝试删除副本。

## 在 Windows x64 上以独立进程运行 Rust 示例

程序拥有当前账号对文件和网络的访问权限，批准前请先审查代码。每次调用都会启动新进程。标准输出只供 SDK 发送回复，记录消息请用 `proposal.log`。

1. 运行 `cargo build --locked -p velto-extension-example --bin velto-extension-process`。把调试构建目录中的 `velto-extension-process.exe` 和[清单模板](../examples/rust-extension/actions.template.json)的副本放在同一目录。
2. 将 `rust.runtime` 设为 `process`，将 `path` 设为 `velto-extension-process.exe`，将可执行文件的 SHA-256 摘要以小写十六进制填入 `sha256`。通过[本地扩展包](packages.zh.md)安装时，请传入 `--allow-process` 并审核生成的汇总清单。
3. 沿用 WebAssembly 的本机启动和预览步骤。将传给 `--actions` 的整份清单的原始字节摘要传给 `--approve-rust-extensions`。若已安装扩展包，请使用 `check --show-manifest` 返回的 `trusted_sha256`。确认 `user.rust_demo` 只提议一条 `edit_track` 命令后再提交改名。

[进程执行器](../engine/src/scripts/rust/process.rs)会在临时工作目录中启动已核验的程序副本，不传入参数。[SDK](../sdk/rust/src/wire.rs) 从标准输入读取一条请求，向标准输出写入一条回复。每帧先用四字节小端无符号整数表示长度，再写入相应字节数的 UTF-8 JSON。请求上限为 32 MiB，回复上限为 1 MiB。每个流传完一帧就应关闭。引擎会丢弃标准错误输出。即使回复完整，标准输出末尾多写一个换行、程序退出后仍有后代进程持有管道写端，或退出码非零，都可能导致回复无效。

用任务号调用 `get_actions_status` 查看结果。若 `cancel_action` 接受了取消请求，任务状态变为 `cancelled`。超时或回复无效时，状态为 `failed`。两种情况下都不会应用提议的编辑。引擎报告取消或超时时，后台线程可能还在终止进程和清理临时文件。程序已经在外部执行的操作无法通过取消来撤销。

## 键盘层与定时 MIDI

用 `list_actions` 和 `describe_action` 查看 SDK 使用的动作 ID 和参数模式。MCP 只列出已公开的动作。工程、已保存的布局和快捷键绑定都不能安装脚本或授予权限。请在本机受信清单中只授予各动作所需的权限。

| 权限 | 允许的操作 |
| --- | --- |
| `ui.read` | 读取 `ctx.keyboard.available`、`window`、`active_layer`、`stack`、当前生效的 `midi` 默认值，以及 `layers` 中已保存的层 ID。可指定 `execute_action.window`，省略时使用焦点窗口。 |
| `ui.write` | 调用 `ctx.keyboard.activate_layer("piano")` 替换该窗口的临时层栈。传入 `"default"` 可清空层栈。 |
| `keyboard.write` | 调用 `create_layer` 和 `bind` 在本地偏好设置中追加层和绑定，关闭桌面端后仍可使用。 |
| `midi.write` | 读取 `ctx.midi.time_us`，在内部轨道上调度或取消定时音符。该权限不允许访问外部设备。 |

以下动作需要前三项权限。它只创建一次新层，并在桌面可用时激活该层。

```python
def run(ctx):
    if "lead" not in ctx.keyboard.layers:
        ctx.keyboard.create_layer("lead", "Lead", extends="piano")
        ctx.keyboard.bind("lead", "ctrl+k ctrl+j", "midi.note",
                          id="accent", when="windowFocus",
                          args={"note": 60, "velocity": 116})
    if ctx.keyboard.available:
        ctx.keyboard.activate_layer("lead")
```

引擎先校验整批键盘操作，再保存设置。层选项和快捷键遵循[键盘规则](keyboard.zh.md)。建层时可以用 `mapping` 指定音阶和物理键序，也可以用 `midi.targets` 指定多条轨道的 ID。按下触发的绑定可在 `tap_hold` 中填写层 ID 和毫秒阈值。重复 ID 会导致操作失败，省略绑定 ID 时会自动分配。已完成的任务会报告 `keyboard.saved`，若请求了切层，还会报告 `requested_layer`。可在下次 `get_context` 时确认实际激活的层。若目标窗口没有当前有效的视图，临时界面请求会返回 `unavailable`，包括面板、工具和叠加层操作。工程编辑可独立执行。

**安排定时音符。** 单独创建一个动作，只需授予 `midi.write` 权限。调用 `ctx.midi.play_note(60, duration_ms=250, velocity=100, channel=1, target="selected_track", delay_ms=100)` 后，脚本无需等到音符结束就能返回。引擎在处理这批请求时确定目标轨道。`duration_ms` 的范围为 1 至 60,000 毫秒。起音时间有两种指定方式，任选其一。

- `delay_ms` 为延迟毫秒数，范围为 0 至 60,000，默认为 0。引擎准备好实时输入后，同一批音符从同一时刻开始计算延迟。
- `at_us` 是引擎单调时钟上的绝对时间，单位为微秒。请参考 `ctx.midi.time_us`，为脚本进程返回结果和引擎准备输入留出时间。校验时，若指定时间已过或超出未来 60 秒的范围，引擎会返回 `invalid`。若准备期间错过任一 `at_us` 指定的起音时间，引擎会拒绝整批请求，返回 `unavailable`。

**查看调度结果。** 已完成任务的 `midi.notes` 按请求顺序列出各音符的 `schedule`、`at_us` 和 `release_us`。控制循环将各批定时音符的事件按到期时间依次处理。同一微秒内先释放、再起音，同类事件按引擎接受请求的顺序处理。起音晚了，释放时间仍保持不变。若已到释放时间，尚未起音的音符就会被跳过。这些规则只适用于定时音符，不保证采样级精度，也不保证与硬件输入之间的先后顺序。

**取消音符。** 再次运行相同 ID 的脚本动作时，可调用 `ctx.midi.cancel(schedule)` 取消尚未起音或已经起音的音符。通过 MCP 运行的动作只能取消通过 MCP 创建的调度。引擎会跳过不匹配的请求，已完成任务的 `midi.cancelled` 只统计实际取消的调度数。停止播放会清除这两类定时音符。

**批量限制。** 每批最多提交 64 项键盘操作、音符起音请求或取消请求。这三类请求应分别提交，并与预览、编辑和其他动作分开。它们都不会改变工程历史。尚未起音和已经起音的定时音符与其他实时输入共用会话的 64 个实时声部。引擎为每个音符预留一个声部和起音、释放所需的队列空间。容量不足时返回 `busy`。

## 编写 Python 操作

定义 `run(ctx, **kwargs)`，也可以直接声明接受的参数名。返回值必须能表示为 JSON。[Python SDK](../tools/velto_sdk/__init__.py) 提供只读快照，支持通过属性或键读取，数组会转换为元组。引擎按授予的权限提供数据。脚本进程不会持有引擎中工程对象的实时引用。

```python
def run(ctx, velocity=96):
    notes = ctx.selection.notes
    if not notes:
        raise ValueError("Select notes first.")
    with ctx.transaction("Set velocities") as tx:
        for note in notes:
            tx.update_note(note, velocity=velocity)
    ctx.log(f"Processed {len(notes)} notes.")
    return {"count": len(notes)}
```

- **查看快照。** 可按权限使用 `ctx.revision`、`ctx.selection`、`ctx.project`、`ctx.transport`、`ctx.mixer`、`ctx.graph`、`ctx.ui`、`ctx.trigger`、`ctx.capabilities` 和 `ctx.events`。音符的 `id` 定位当前实例，`source_id` 指向底层音型中的音符。 授予 `selection.read` 后，`ctx.selection.notes` 会固定脚本启动时跨轨选中的音符实例。用各音符的 `track`、`clip_uid` 和 `id` 编辑实例，用 `project_start` 对齐工程拍位，用 `start` 编辑片段内拍位。有意修改共享音型时才使用 `scope="pattern"`。先按 `source_id` 对重复引用分组，确保每个源音符只改一次。详见[选区和时间范围](guide.zh.md)。
- **识别工程。** 有 `project.read` 权限时，跨会话保存 `(ctx.project.id, note.id)` 等引用前，请先检查 `ctx.project.id_persisted`。要保存临时 ID，需有 `project.write` 权限，可使用 `tx.edit("persist_project_id")` 或 `ctx.actions.invoke("velto.persist_project_id")`。两种方式都支持预览。下次调用时可读取更新后的快照。
- **提出编辑。** 在事务中使用 `tx.update_note`、`tx.add_note`、`tx.delete_note`、`tx.set_track`、`tx.set_key_map`、`tx.route` 或 `tx.edit(op, **fields)`。抛出异常会回滚当前事务块。不支持嵌套事务。脚本进程把所有成功的事务块合为一批编辑建议，由引擎校验后保存。
- 有 `project.read` 权限时，从 `ctx.project.parameters` 查找轨道参数地址，从 `track.get("automation", ())` 读取点。有 `project.write` 权限时，在事务中调用 `tx.set_parameter(address, value)` 写入基础值，加上 `record_at=2.5` 可录制自动化点。`tx.edit_automation(address, "update", point_id="fade", curve="hold")` 会修改该点通向下一点的曲线。
- 对于[已绑定的离线插件参数](adapters.zh.md)，同时授予 `project.read` 和 `plugins.read` 后，同一快照才会包含这些参数行。通过 `tx.set_parameter` 写入或预览需要 `project.write` 和 `plugins.write` 两项权限。嵌套宏及其调用方都需要这两项写权限。每个事务只操作一个实例。这些权限不能用于绑定实例或加载代码。
- 发现、读取、预览或写入[模拟编辑器字段](adapter-runtime.zh.md)还需要 `windows.control`，嵌套宏也一样。请使用当前编辑器代次返回的地址。此权限无法打开编辑器或授权访问其他窗口。
- **查看或撤回历史。** 有 `actions.invoke` 和 `project.read` 权限时，单独调用 `velto.list_transactions` 或 `velto.list_commits`，在已完成任务的 `history` 中读取结果。调用 `velto.undo` 或 `velto.redo` 时提供预期的 `transaction_id`。受管工作区可先用 `preview: true` 调用 `velto.revert_transaction` 或 `velto.revert_commit`。历史步骤可能包含设备状态和素材，因此修改及反向预演还需 `project.write`、`plugins.read`、`plugins.write` 和 `media.read` 权限。每次请求须单独执行，不能与编辑或脚本预览混用。是否保存由用户另行决定。
- **安排操作。** `ctx.actions.invoke("velto.seek", beat=4)` 与 `ctx.actions.seek(4)` 会提交相同的请求。其他辅助方法有 `play()`、`pause()`、`stop()` 和 `select(track, clip)`。要操作桌面界面，可以通过 `ctx.ui.show_panel(panel)` 和 `ctx.ui.set_tool(tool)` 提交请求。这些调用会延后执行，并且需要相应权限。
- **自定义导出。** 同时授予 `actions.invoke` 和 `exports.write` 后，每次运行可调用一次 `velto.queue_exports`、`velto.export_wav`、`velto.cancel_export` 或 `velto.retry_export`，需与工程编辑和播放控制分开执行。有 `project.read` 权限时，可从 `ctx.project.tracks` 按所需顺序生成 `outputs`，为每个来源指定路径。例如，`ctx.actions.invoke("velto.queue_exports", outputs=outputs, priority=5)` 会使用调用时的工程版本。提交后可从脚本任务的 `export_jobs` 获取导出任务 ID。下次运行时可凭 `transport.read` 权限读取 `ctx.transport.exports`，也可通过[队列接口](guide.zh.md)查看完成情况。
- **工程模板。** 授予 `templates.read` 后，`ctx.templates` 会列出脚本启动时可用的模板 ID。再授予 `files.write` 就能调用 `ctx.actions.invoke("velto.new_from_template", id="Band", path="first.veltopack")`。请选择尚未使用的工程包路径。调用 `ctx.actions.invoke("velto.save_template", id="Band")` 保存模板需要 `project.read` 和 `templates.write`。这两种文件操作都要单独提交。引擎会检查任务启动时的版本号。`new_from_template` 命令返回 `created: true`、`revision` 和新工程包的绝对路径 `project`。当前会话仍打开原工程。日常使用可通过[会话管理器](collaboration.zh.md)打开新工程包。要执行 Python 初始化操作，请为新工程包启动独立直连会话，并通过 `--actions` 显式加载已审阅的清单。
- **从备份恢复。** 只有允许查看本机各工程备份元数据（包括原件路径）的脚本才应授予 `backups.read`。从 `ctx.backups` 中选取一项。调用 `ctx.actions.invoke("velto.recover_backup", id=entry.id, path="recovered.veltopack")` 还需 `actions.invoke` 和 `files.write`。请选择尚未使用的工程包路径，在非预览模式下单独提交。引擎会检查任务启动时的版本号，保存独立副本，保留当前工程且不授予信任。
- **报告结果。** 使用 `ctx.log(message)` 或 `print()`。[脚本进程](../engine/src/scripts.rs)最多返回 64 条日志，每条最多 512 个字符。任务失败、取消或超时时，引擎会丢弃未提交的脚本编辑。
- **读取实时变更。** 获得 `events.read` 权限后，可调用 `ctx.events.read()` 或轮询短期订阅。筛选、权限检查和事件缺失时的恢复方法见[事件指南](events.zh.md)。

**绘制只读参考标记。** 拥有 `selection.read` 和 `ui.write` 权限的脚本可以在钢琴卷帘中可编辑音符的下方画出选中的参考音符。每个标记使用工程拍位、MIDI 音高和四个 RGBA 字节。脚本自行选择音符与颜色。桌面端显示一个最多包含 256 个标记的叠加层。新请求会替换原有标记，空列表可清空标记，工程版本变化后标记会隐藏。标记不能被选中或编辑。请将此界面请求与工程编辑、预览分开提交。

```python
def run(ctx):
    marks = [
        dict(start=n.project_start, length=n.length, midi=n.midi, rgba=[90, 150, 220, 90])
        for n in ctx.selection.notes[:256]
    ]
    ctx.actions.invoke("ui.piano_overlay", marks=marks)
```

脚本进程接受的源码最大为 256 KiB，请求最大为 32 MiB，响应最大为 1 MiB。每次响应最多可提出 4,096 项编辑和 64 个延后执行的操作。引擎校验可能采用更严格的限制。脚本可使用标准库和内嵌 SDK。隔离的解释器不会从第三方包目录或工程目录导入模块。

## 记录操作输入和点拍测速

播放控制栏的**点拍**按钮只打开浮窗或将浮窗置于前台，不记录样本。要记录一次点拍，可按浮窗内的大号**点拍**按钮、使用绑定的快捷键或触发工具栏上的点拍动作。每次操作都会调用一次 `velto.tap_tempo`。关闭浮窗会清空桌面端预览，并为仍在计拍的各路输入排队发送重置请求。客户端可以直接通过 `execute_action` 测速，无需打开浮窗。

桌面端在收到输入的那一帧，使用同一个单调时钟记录鼠标按下和快捷键按下的时刻。每次 `execute_action` 都可以携带 `input`，其中 `time_us` 是以微秒为单位的整数，`source` 为 `pointer`、`keyboard` 或 `client`。不同输入时钟应使用不同的 `window` ID，无界面客户端也一样。提供桌面快照时，快照里的窗口必须与之相符。

获准使用 `ui.read` 的脚本可以读取 `ctx.trigger.id`、`origin`、`window` 和 `panel`。带时间戳的调用还会提供 `source`、`time_us` 和只读的 `history`。记录从早到晚排列，包含本次输入。每条记录都有来源、输入时刻和引擎用自身时钟记录的 `received_us`。计算间隔只使用输入时刻。两个时钟的起点不同，无法通过相减测量网络延迟。未获 `ui.read` 权限时，触发信息只包含操作 ID 和调用来源。

引擎按调用来源、窗口和操作分别保留当前工程版本的最近九次输入，最多保留 128 组，空闲 30 秒后过期。输入时间戳必须递增。通过 CLI 或 MCP 测速时，每个四分音符调用一次 `execute_action`，传入以下参数，并在每次按下时更新 `time_us`。

```json
{"id":"velto.tap_tempo","window":"pad","input":{"source":"client","time_us":1000000}}
```

`arguments.mode` 默认为 `tap`。返回值包含 `window`、`revision`、`count`、`last_time_us` 和 `bpm`（第二次点拍前为 null）。间隔短于 150 毫秒会被拒绝，超过三秒会重新起拍。引擎取最近至多八个间隔的平均值，达到四个间隔后先去掉最短和最长的各一个，最终速度四舍五入到 0.01 BPM。

保持 ID 和窗口不变，省略 `input`，将 `arguments.mode` 设为 `status`、`reset` 或 `apply`。应用时在顶层传入预览的 `revision`，并通过 `arguments.last_time_us` 防止后来的点拍改变待确认的结果。发生冲突时文件保持原样。应用成功后，引擎通过 `set_tempo` 设置速度并清空预览。

拥有 `ui.read` 和 `actions.invoke` 权限的脚本可以单独调用 `ctx.actions.invoke("velto.tap_tempo")`。即使工作进程稍后才完成，引擎也会使用原始触发信息。确认应用时传入 `mode="apply"`，还需要 `project.write` 权限。延迟执行的结果可从任务的 `tap_tempo` 字段读取。

## 自动设置循环范围

要实现桌面端**重置循环范围**绑定（`velto.reset_loop_range`）的效果，可通过 CLI 或 MCP 直接调用 `set_transport`，传入 `{"loop_start":0,"loop_end":0}`。这会将范围恢复为整个工程，保留循环开关和选区。要单独切换循环开关，请调用 `loop`，传入 `{"enabled":true}` 或 `{"enabled":false}`。这些操作改变会话状态，不增加工程撤销记录。

## 在受管会话中自动操作草稿

使用[受管会话](collaboration.zh.md)时，请保持 `velto-cli session --manager` 或 `velto-cli mcp --manager` 运行。调用 `list_sessions` 和 `bind_session` 后刷新 MCP 工具列表。每次路由工程请求都要带上 `session_id`。仅在绑定时提供凭据并选择 `workspace`。上面的固定端口示例使用共享工作副本和受信脚本清单。受管桥接程序不开放 `execute_action`。

若要单独工作，请为该连接指定 `"workspace":"independent"`。可直接编辑的所有者和编辑者默认使用 `"shared"`。贡献者、审核者和查看者各自隔离。权限允许时，使用同一 Actor 凭据的多条连接可以选择不同的工作区。

以下 `tools/call` 参数用于读取工作区状态和上次保存的文档。把 `SESSION` 换成已绑定的会话 ID。

```jsonl
{"name":"draft_status","arguments":{"session_id":"SESSION"}}
{"name":"shared_snapshot","arguments":{"session_id":"SESSION"}}
```

在常驻 CLI 中发送下面这一行，即可查询相同的草稿状态。

```json
{"op":"draft_status","session_id":"SESSION"}
```

1. 使用回复前先检查 `ok`。直接从 `draft_status` 的 `result` 中读取 `workspace`、`can_save`、`behind`、`base_revision`、`shared_revision`、`revision` 和 `dirty`。用 `get` 查看工作区文档，执行编辑或 `transaction` 时传入该文档的 `revision`。可用字符串 `name` 为这批编辑命名，方便在历史中查找。
2. 轮询 `sync` 时，将上次的工作区修订号填入 `since`。若 `result.document` 为 `null`，请保留上次的文档，仍要检查 `result.draft.shared_revision`。切勿用 `shared_snapshot` 返回的已保存版本号代替工作区修订号。
3. 若 `behind` 为真，调用 `sync_workspace` 时传入工作区 `revision` 和 `preview: true`。核对 `diff` 和 `changed` 后，沿用该修订号并改传 `preview: false`，即可在保留草稿修改的同时合入已保存的修改。下次请求请使用返回的 `revision`。
4. 选择如何处理待保存的修改。若返回 `conflict`，请先对照 `get` 和 `shared_snapshot` 再调整请求。若返回 `denied`，请核对当前授权。

| 目标 | 使用当前工作区 `revision` 的请求 |
| --- | --- |
| 保存 | 检查 `can_save`，核对整个工作区，包括其他参与者的修改。`save_package` 可接收字符串 `message`。直接发布需要 `edit` 和 `save`。所有者默认拥有 `save`，编辑者须显式获授。用 `shared_snapshot` 确认保存结果。 |
| 提交审核 | 贡献者通过提案发布修改。调用 `submit_draft` 并提供 `title` 会返回 `proposal_id` 和 `version`，不会直接发布。更新或撤回待审提案时，请把这两个字段传给 `update_draft_proposal` 或 `withdraw_draft_proposal`。只有更新时要传入新的 `title`。无论接受还是拒绝，审核者都应在调用 `resolve_proposal` 时传入已审核的 `version`。第 1 版之后必须传入。 |
| 保留或丢弃 | `keep_draft` 会在本机保留草稿。没有已保存的工程 ID 时，只能在未经改动的原文件上恢复共享工作区。调用 `discard_draft` 时请设置 `only_mine: true`，保护其他编辑者的修改。 |

通过 CLI 或 MCP 在受管会话中执行 `undo` 或 `redo` 前，请用同一工作区修订号 `revision` 下的 `list_transactions` 和 `get` 核对目标步骤。下一步可能来自其他 Actor。传入该修订号，将对应的 `status.undo_id` 或 `status.redo_id` 原样填入 `transaction_id`。若 ID 为 `null` 或目标有变，请停止操作。撤销和重做只修改工作区，不发布。

使用已绑定的 [Node.js 客户端](javascript.zh.md)时，用 `draftStatus()` 检查工作区，用 `syncWorkspace(revision, true)` 预演合并。将核对过的步骤 ID 传给 `undo(revision, status.undo_id)` 或 `redo(revision, status.redo_id)`。撤回较早的事务或 Git 提交时，请参阅[操作指南](guide.zh.md)。

## 通过 MCP 调用

在上述示例的直连会话中，在桌面端选中音符，调用已开放的 `user.humanize_notes` 工具，传入 `amount` 和 `seed`。需要显式指定选区时，使用上述 PowerShell 请求中的字段调用 `execute_action`。随后用 `get_actions_status` 查看进度。MCP 客户端可以调用已批准且对其开放的操作。安装新脚本仍需使用本机清单。

要检查编辑器草稿，可直接调用内置工具 `source_language`，无需脚本清单。在直连会话中，将以下参数传给 `tools/call`，即可复现[指南中的补全示例](guide.zh.md)。每次都要发送完整草稿，在本地应用建议时应使用相同的 UTF-8 字节序列。

```json
{"name":"source_language","arguments":{"method":"completion","source":"velto 1\nbar","version":7,"offset":11}}
```

解析第一个文本内容项中的 JSON。先检查 `ok`，确认 `result.version` 与当前草稿版本一致，再使用 `result.items`。本例中的建议为 `{"start":8,"end":11,"text":"bars"}`。补全建议不会改变工程。

在直连会话中，`undo` 和 `redo` 必须传入当前 `revision`，可选传入 `transaction_id`。从 `result.history` 查看实际撤销或重做的编辑，从 `result.status.undo_id` 或 `result.status.redo_id` 查看下一步。桌面端调整网格和吸附的操作只进入本地历史。`ctx.trigger.history` 中的输入样本独立于这两种历史。
