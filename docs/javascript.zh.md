# 在 Node.js 中使用 Velto

[English](javascript.md) | 中文

[JavaScript 客户端](../tools/velto-js/index.mjs)使用 Node.js 22.13 或更高版本内置的 WebSocket。直接导入模块即可，无需安装 npm 包，也无需运行 CLI 或 GUI。同目录的 [TypeScript 声明](../tools/velto-js/index.d.mts)描述了请求选项、按需选取的字段和返回值。

## 在副本上预览编辑

在仓库根目录打开 PowerShell，构建引擎并使用临时工程和设置文件。选择一个未占用的端口，保持此终端运行。

```powershell
cargo build -p velto-engine --locked
$demo = Join-Path $env:TEMP "velto-js-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination "$demo.velto"
.\target\debug\velto-engine.exe "$demo.velto" --settings "$demo.json" --port 47352
```

在仓库根目录打开第二个终端，传入相同的端口和 1 到 127 之间的力度值。[示例](../examples/javascript/preview.mjs)会打印第一个音符的原始字段、请求的力度、修订号以及文本是否会发生变化。文件和撤销历史保持不变。用完后在第一个终端按 Ctrl+C 停止引擎。

```powershell
node .\examples\javascript\preview.mjs 47352 96
```

## 连接与信任边界

只运行可信的 Node.js 代码。它以你的账户独立运行，默认连接 `ws://127.0.0.1:47351/v1`。本地客户端可以访问共享会话，包括写入工程、撤销编辑和调用已安装的操作。引擎没有按客户端区分的登录机制。请仅在本机使用该端点。引擎会拒绝带有 `Origin` 请求头的浏览器连接。

[Python 工作进程](automation.zh.md)接收按权限筛选的快照，并将拟议的编辑交回引擎。解释器仍有操作系统访问权限。Node.js 客户端直接调用运行中的引擎，不受工作进程权限的约束。它无法安装处理程序或提交待执行的代码。运行脚本操作要求引擎在启动时加载本机已批准的清单，并且需要 Python 3.10 或更高版本。`origin` 用于标记事件来源，不能证明身份。

将以下代码保存为仓库根目录下的 `.mjs` 文件并运行。编辑前检查 `document.file` 和 `document.error`。后续片段都放在 `try` 块内，使用同一个 `client`。

```js
import { connect } from "./tools/velto-js/index.mjs";
import { previewNote } from "./examples/javascript/preview.mjs";

const client = await connect({ port: 47352, timeoutMs: 8000 });
try {
  const { document } = await client.get();
  console.log(document.file, document.error);
  console.log((await client.listCapabilities()).limits);
} finally {
  client.close();
}
```

调用返回引擎的 `result`。操作被拒绝时会抛出 `VeltoError`，其中包含 `code`、`message`，以及引擎提供的 `revision`（如有）。并发调用在同一条连接上依次执行。建立连接和每个已发送的请求分别计时，默认超时时间均为 8 秒。连接空闲 30 秒后，引擎可能将其关闭。超时、断连或回复格式错误会停止队列。若写入结果未知，请重新连接并读取当前状态，再决定是否重试。客户端不会自动重试。

## 查询、预览与撤销

`query` 支持 `tracks`、`clips`、`patterns`、`notes`、`nodes`、`parameters`、`automation`，以及向 MCP 公开的 `actions`。用 `filter` 精确匹配，用 `fields` 选择列，用 `offset` 和 `limit`（1–500）分页。如果翻页时修订号发生变化，请重新查询工程。`getContext` 始终返回修订号。没有窗口时请显式传入 `selection`。

用 `client.getParameter(address, beat)` 读取指定工程拍位置的曲线值。省略 `beat` 可获取基础值。将 `set_parameter` 和 `edit_automation` 放入同一批次即可一起预览和提交。

用 `client.convertTime({ bar: 2, beat_in_bar: 3 })` 查询从 1 起算的小节与拍位。也可单独传入从 0 起算的 `beat`、`seconds` 或 `frame`，用 `sample_rate` 指定帧换算的采样率。返回结果包含该位置的四分音符数、速度和拍号。一个 `edit_time_map` 事务可以同时修改速度和拍号，提交前可从预览中读取 `project.time_map`。`client.get()` 的 `midi_ports` 字段列出本机已批准的端口及其连接状态。

```js
const page = await client.query("notes", { limit: 1 });
const [note] = page.items;
if (!note) throw new Error("No notes");
const selection = { track: note.track, clip: note.clip, note_ids: [note.id] };
const context = await client.getContext({ fields: ["selection", "events"], selection });
if (context.revision !== page.revision) throw new Error("Refresh the selection");
console.log(context.selection.notes, context.events.cursor);
```

`clip` 是所选片段在轨道内的 ID，`clip_uid` 是跨轨道保持稳定的片段放置 ID。音符的 `id` 标识单个实例，`source_id` 标识共享音型中的原始事件。编辑实例时，偏移量以片段内的拍数表示。编辑音型时，使用原始音型的拍数和音高。编辑字段和作用范围见[操作指南](guide.zh.md)。

下面的示例会**写入副本并立即撤销整批编辑**。`previewNote` 调用 `previewTransaction`，通过 `preview` 返回拟议的 `source` 和 `project`。提交时沿用预览的修订号以及同一组顺序不变的编辑。只在外层请求指定修订号。产生变更的批次会增加一个共享撤销步骤。如果没有变更，请跳过撤销，以免撤销之前的编辑。

```js
const { edits, preview } = await previewNote(client, 96);
if (preview.changed) {
  const saved = await client.transaction(preview.revision, edits);
  if (saved.changed) await client.undo(saved.revision);
}
```

`redo` 接受 `undo` 返回的修订号。遇到 `conflict` 时，请获取当前文档和 ID，协调变更后重新预览。

调用 `listPluginDevices()` 查看[离线设备和保留的预设](plugin-history.zh.md)。将返回的修订号和一项变更传给 `editPluginDevice(revision, change)`。要预览，请在 `previewTransaction` 中单独传入一条 `edit_plugin_device`。指定 `new_instance` 即可在预览和提交时使用相同的 ID。这些调用都不会加载插件或打开编辑器。

## 查看可用操作并跟踪任务

`listActions()` 返回本机操作目录，包括未向 MCP 公开的操作。检查 `error` 了解清单加载错误，通过 `describeAction(id)` 查看 `inputSchema`、`when` 和权限。内置操作和宏直接返回操作结果。调用脚本时，第二个参数传入 `{ arguments, selection, revision }`，使用查询选区时获得的修订号。默认调用来源是 `node`。

调用编辑脚本时可传入 `preview: true`，在任务完成后检查 `edits` 和 `base_revision`。跨轨选择时传入 `tracks`、`clip_uids` 和 `range`，范围的 `start` 和 `end` 使用工程拍位。通过 `change_id` 在[事件](events.zh.md)中跟踪任务。动作事件的 `origin` 为动作 ID，`source` 为客户端标识。

```js
const { actions, error } = await client.listActions();
if (error) throw new Error(error);
const info = await client.describeAction("velto.status");
console.log(actions.length, info.inputSchema);

async function runAction(id, options) {
  const result = await client.executeAction(id, options);
  if (result.job === undefined) return result;
  return client.waitForAction(result.job);
}
console.log(await runAction(info.id));
```

`getActionsStatus()` 列出近期任务。传入任务号即可筛选。`waitForAction(job)` 会轮询到 `completed`、`failed` 或 `cancelled` 为止。即使调用成功，也要检查返回的任务状态。`cancelAction(job)` 会丢弃脚本尚未提交的编辑。如果任务已经结束，取消操作会失败。关闭连接不会取消任务。

## 读取事件并释放订阅

可以轮询 `getChanges({ since: cursor, topics })` 并保存返回的 `cursor`，也可以使用带有独立游标的订阅。引擎保留最近 512 条事件。遇到 `truncated` 时请刷新受影响的状态。遇到 `rate_limited` 时请等待一段时间再轮询。关闭连接后订阅仍然存在，请在关闭前释放订阅。

```js
const { subscription } = await client.subscribeEvents({ topics: ["action"] });
try {
  await client.executeAction("velto.status");
  const changes = await client.getChanges({ subscription });
  if (changes.truncated) await client.getActionsStatus();
  else console.log(changes.events);
} finally {
  await client.unsubscribeEvents(subscription);
}
```

## 验证客户端

构建引擎后，在仓库根目录运行[连接测试](../tools/velto-js/client.test.mjs)和[无界面测试](../tools/velto-js/engine.test.mjs)。后者使用临时工程副本、独立设置文件和空闲的回环端口。只有任务测试要求 `PATH` 中有 Python。如果已安装 TypeScript，可运行 `tsc --strict --noEmit --module nodenext tools/velto-js/types.test.mts` 检查[类型示例](../tools/velto-js/types.test.mts)。

```powershell
node --test tools/velto-js/client.test.mjs tools/velto-js/engine.test.mjs
```
