# 在 Node.js 中使用 Velto

[English](javascript.md) | 中文

[JavaScript 客户端](../tools/velto-js/index.mjs)使用 Node.js 22.13 或更高版本内置的 WebSocket。直接导入模块即可，无需安装 npm 包，也无需运行 CLI 或 GUI。同目录的 [TypeScript 声明](../tools/velto-js/index.d.mts)描述了请求选项、按需选取的字段和返回值。

## 在副本上预览编辑

在仓库根目录打开 PowerShell，构建引擎并将出厂工程包复制到临时路径。使用独立设置和空闲端口，保持此终端运行。

```powershell
cargo build -p velto-engine --locked
$demo = Join-Path $env:TEMP "velto-js-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\assets\templates\Sketch.veltopack -Destination "$demo.veltopack"
.\target\debug\velto-engine.exe "$demo.veltopack" --settings "$demo.json" --port 47352
```

在仓库根目录打开第二个终端，传入相同的端口和 1 到 127 之间的力度值。[示例](../examples/javascript/preview.mjs)会打印第一个音符的原始字段、请求的力度、修订号以及文本是否会发生变化。文件和撤销历史保持不变。用完后在第一个终端按 Ctrl+C 停止引擎。

```powershell
node .\examples\javascript\preview.mjs 47352 96
```

## 连接与信任边界

只运行可信的 Node.js 代码。它以你的账户运行。请仅在本机使用引擎端点。引擎会拒绝带有 `Origin` 请求头的浏览器连接。

### 加入受管工程

在 Windows x64 上，先通过启动器部署 `target/use` 并打开[受管会话](collaboration.zh.md)。将下例保存为仓库根目录下的 `.mjs` 文件，把 `SESSION` 和 `Review.veltopack` 换成已核对的会话 ID 和外层工程包路径。`connect` 会在同一条连接上先调用 `describe` 核对会话 ID 和传入的路径，再发送 `bind_session`。核对不符时会断开连接，不发送凭据。

```js
import { connect, createManager } from "./tools/velto-js/index.mjs";
import { resolve } from "node:path";

const manager = createManager({ managerPath: resolve("target/use/velto-manager.exe") });
const { sessions } = await manager.listSessions();
const row = sessions.find(s => s.session_id === "SESSION" && s.project === resolve("Review.veltopack"));
if (!row) throw new Error("Session unavailable");
const actor = "Arrangement review";
const reader = await connect({ ...row, actor });
try {
  const { actor_id, client_id } = reader.binding;
  const { participants } = await reader.listParticipants();
  const me = participants.find(p => p.client_id === client_id);
  if (!me) throw new Error("Connection unavailable");
  console.log(actor_id, client_id, me.role, me.tracks, me.capabilities);
} finally {
  reader.close();
}
```

`actor` 仅用于显示。省略 `credential` 会创建新的 `viewer` 身份，即使已有同名参与者。要保留该身份，请在关闭连接前将 `reader.binding.credential` 存入私有凭据库，并与该工程关联。严禁将凭据记入日志、广播或写入工程。凭据是由 64 位小写十六进制数字组成的随机字符串。该属性不可枚举，对象展开和 JSON 序列化都会略过它。

`reader.close()` 只断开当前连接。重连时，核对最新的会话记录，用保存的凭据调用 `connect({ ...row, actor, credential })`。引擎会重新验证凭据。重连成功后，`actor_id` 保持不变，连接获得新的字符串 `client_id`，回包不再包含凭据。凭据无效或已被撤销时，绑定失败。

`reader.binding` 记录初始授权。要查看当前权限，请在 `(await reader.listParticipants()).participants` 中按 `client_id` 匹配。列表包含已验证的桌面连接。连接期间，从列表中选取目标记录，调用 `reader.followSelection(true, target.client_id)` 跟随其选区。调用 `reader.followSelection(true)` 跟随已验证的桌面，调用 `reader.followSelection(false)` 停止跟随。可在自己的记录中查看 `following` 和 `following_client_id`。

### 选择工作区并对照已保存的修改

每条受管连接都可以在调用 `connect` 时传入 `workspace: "shared"` 或 `workspace: "independent"`。省略时由引擎选择。可直接编辑的所有者和编辑者默认使用 `"shared"`。贡献者、审核者和查看者各自隔离。权限允许时，使用同一凭据的两条连接可以选择不同的工作区。每个 `client_id` 的初始选区独立，跟随选区不会切换工作区。

绑定后或授权变更后，请调用 `draftStatus()`。返回值的顶层包含 `workspace`、`can_save`、`revision`、`dirty`、`base_revision`、`shared_revision` 和 `behind`。编辑、撤销、审核和保存都使用**工作区修订号**。用 `get()` 读取当前文档，用 `sharedSnapshot()` 读取上次保存的文档。即使 `sync(revision)` 返回 `document: null`，也要检查 `draft.shared_revision`，了解是否有新保存的版本。

若 `behind` 为真，最新保存版本已超过草稿的基础版本 `base_revision`。调用 `syncWorkspace(revision, true)` 查看 `diff` 和 `changed`。核对后沿用该修订号调用 `syncWorkspace(revision, false)`，即可在保留草稿修改的同时合入已保存的修改。下一步请使用返回的 `revision`。

- `keepDraft(revision)` 会在本机保留尚未发布的修改。请重新打开原工程包，用同一身份重新连接并选择同一工作区。恢复独立草稿需要已保存的工程 ID。若尚未保存 ID，只有在原工程包保持不变时才能恢复共享工作区。撤销和重做记录的保留量取决于[历史上限](studio.zh.md)。
- `discardDraft(revision)` 丢弃当前工作区待保存的修改，重新载入最新保存版本。请先与共用此工作区的所有人确认。其他工作区保留各自的草稿。

### 授权与审核编辑

具备全局 `manage` 后，可使用稳定的 `actor_id` 调用 `client.setParticipant(actorId, role, tracks, capabilities)`。Contributor 必须至少指定一条已有轨道。其他角色省略 `tracks` 或传入 `[]` 时范围为全工程。省略 `capabilities` 时使用角色默认能力。显式列表会替换默认能力，须列出要保留的每一项。只能授予自己拥有的能力。传入 `[]` 会移除全部能力。

| 角色 | 默认能力 |
| --- | --- |
| `owner` | `edit`、`save`、`structure`、`propose`、`review`、`manage`、`files`、`plugins`、`devices`、`transport`、`undo` |
| `editor` | `edit`、`structure`、`propose`、`review`、`undo` |
| `contributor` | `edit`、`propose`、`undo` |
| `reviewer` | `propose`、`review` |
| `viewer` | 只读 |
| `revoked` | 无权访问工程 |

例如，`await client.setParticipant(actorId, "contributor", ["keys"], ["propose"])` 允许该身份在 `keys` 轨道上提交提案，但不能直接编辑。引擎会对直接调用和嵌套操作重新检查能力和轨道范围。文件、插件、设备和播放控制操作仍须满足各自的本机授权、独立审批、设备归属或私有控制通道要求。

用 `transaction(revision, edits, name)` 可为一批编辑指定可选名称。要预演合并，请调用 `mergeTransaction(revision, edits, { preview: true })`，再传入 `{ base: preview.base }`，沿用相同的修订号和编辑内容。两种编辑在发布前都留在工作区。

**保存工作区。** 直接发布需要 `edit` 和 `save`。所有者默认拥有 `save`。要在保留编辑者默认能力的同时授予保存权限，请传入 `["edit", "structure", "propose", "review", "undo", "save"]`。调用 `savePackage(revision, message)` 前，请检查 `can_save` 并核对整个工作区。有修改时，保存会生成 Git 提交并保留撤销、重做记录。提交说明可选，提交内容可能包含其他参与者的修改。引擎会复核权限并合并互不影响的修改。遇到 `conflict` 时，请先比较 `get()` 与 `sharedSnapshot()` 的结果，检查工程包是否被外部替换，再决定是否重试。

**提交审核。** 贡献者通过提案发布修改。有 `propose` 权限时，可调用 `submitDraft(revision, title)` 固定一份文本差异，后续编辑不会进入该版本。草稿提案不能包含私有资源，也不能更改媒体引用。若要基于最新保存版本提出一组编辑，请在当前视图已同步到该版本且没有待保存修改时调用 `proposeTransaction(revision, edits, title)`。

- 作者可用待审草稿提案的 `proposal_id` 和当前 `version` 调用 `updateDraftProposal(revision, proposalId, version, title)` 或 `withdrawDraftProposal(revision, proposalId, version)`。更新会根据当前草稿生成新版提案。
- 有 `review` 权限时，请检查 `listProposals()` 返回的 `diff`、`stale`、`can_accept` 和 `can_reject`。对于 `kind: "draft"`，`edits` 数组为空。调用 `resolveProposal(revision, proposalId, accept, version)` 时，请传入自己的工作区修订号和已审核的提案版本。第 1 版之后，接受和拒绝都必须指定版本。接受时会复核双方授权，只发布审核过的修改。拒绝提案不会修改工程包。

### 撤销工作区步骤或撤回较早的修改

撤销和重做需要 `edit`、`undo` 和受影响范围的访问权限。请查看 `listTransactions()` 返回的 `{ revision, transactions }`。每行包含数字 `id`、`actor_id`、`name` 和 `applied` 标记。不同参与者的编辑按工作区顺序撤销。将核对过的修订号和步骤 ID 传给下面的函数。

```js
async function undoReviewed(client, revision, transactionId) {
  const view = await client.get();
  if (view.revision !== revision || view.status.undo_id === null ||
      view.status.undo_id !== transactionId) {
    throw new Error("Review the current workspace history");
  }
  return client.undo(view.revision, view.status.undo_id);
}
```

受管 Node.js 客户端必须传入同一修订号下对应的 `status.undo_id` 或 `status.redo_id`。重做前，重新读取 `{ revision, status }`，核对目标后调用 `client.redo(revision, status.redo_id)`。若 ID 为 `null` 或目标有变，请停止操作。协议中的这些 ID 和提案版本是 64 位无符号整数。SDK 只接受非负安全整数。另一个接口 `listChanges()` 返回供 `undoChange(revision, { transaction_id })` 使用的字符串 ID。撤销本人符合条件的修改前，请核对 `objects`、`can_undo` 和 `blocked_reason`。

- 要撤回已应用的步骤，请用 `revertTransaction(revision, transactionId, true)` 预演。对于已保存的版本，请查看 `listCommits()` 返回的 `commits`。核对 `message`、`author`、`committer` 和 `tags` 后，将字符串 `id` 传给 `revertCommit(revision, commit, true)`。一次提交可能包含多个参与者的多笔事务。
- 两种预演都返回 `revision`、`diff`、`changed` 和 `conflicts`。逐项比较冲突中的 `current` 和 `original`。在可选的第四个参数 `resolutions` 中，将各冲突的 `id` 映射到 `"current"`、`"original"` 或 `{ manual: "replacement text" }`。对于 `project:source`，选择会作用于整个源文件。带上这些选择重新预演。确认差异正确且冲突已清除后，沿用同一修订号，将预演参数改为 `false` 再调用。有改动时，草稿会新增一笔事务。发布还需另行保存。
- 有相应权限时，可用 `setSnapshotTag(name, commit)` 创建新标签，用 `setSnapshotTag(name, null)` 删除标签。若要用整个已保存版本替换工作区内容，请先保留待保存的修改，再用 `restoreSnapshot(revision, commit, true)` 预演。核对后改传 `false` 再调用。备份和恢复选项见[操作指南](guide.zh.md)。

### 在无界面模式下新建受管工程

沿用上文的导入和 `manager` 声明。在可写目录中选择尚未使用的 `.veltopack` 绝对路径，并自行提供将凭据存入私有凭据库的函数。**调用此函数会创建工程包，并将 108 BPM 的速度设置提交到工程包。** 目标已存在时，`create: true` 会失败。只有在无界面模式下显式指定 `claim_owner: true` 并成功新建时，才会返回所有者凭据。调用 `connect` 时须显式传入该凭据。重新打开工程包或复用会话都无法取回凭据。

```js
async function createSong(project, saveCredential) {
  const created = await manager.openSession({
    project, desktop: false, create: true, claim_owner: true,
  });
  if (!created.credential) throw new Error("No owner credential");
  await saveCredential(created.project, created.credential);
  const owner = await connect({
    ...created, actor: "Composer", credential: created.credential, workspace: "independent",
  });
  try {
    const { revision, workspace } = await owner.draftStatus();
    if (workspace !== "independent") throw new Error("Check workspace");
    const edit = await owner.transaction(revision, [{ op: "set_tempo", tempo: 108 }], "Set tempo");
    const draft = await owner.draftStatus();
    if (!draft.can_save || draft.revision !== edit.revision) throw new Error("Review draft and save access");
    await owner.savePackage(edit.revision, "Start at 108 BPM");
  } finally {
    owner.close();
  }
}
```

若要只在本机保留独立草稿，暂不发布，请将保存调用换成 `await owner.keepDraft(edit.revision)`。断开连接后会话仍在运行。要为已有工程包打开桌面端，请将其绝对路径传给 `manager.openSession({ project, desktop: true })`。共享修改前，请核对桌面端实际使用的工作区。

### 连接普通会话

后续示例使用固定端口的普通会话。默认端点为 `ws://127.0.0.1:47351/v1`。普通会话没有按客户端区分的登录机制。本地客户端共享同一单用户工作区、选区、历史记录和已安装的操作。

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

普通连接的 `get()` 快照必含 `build` 和 `midi_ports`。后者列出本机已批准的端口和连接状态，并始终提供 `desktop`、`auto_connect` 和 `remembered`。`status.exports` 中的每个导出任务都包含 `tail_frames`、`format` 和 `bit_depth`。字段取值和采样率见[导出格式](export-formats.zh.md)。有损格式无论码率如何都报告 `16`。请等到状态为 `completed` 再确认文件已发布。受管参与者的 `get()` 包含 `build`、`session_id`、`revision`、`document`、`status`、`cursor`、`draft` 和 `package.dirty`。`package.dirty` 和 `draft.dirty` 都表示工作区是否有尚未发布的修改。

调用返回引擎的 `result`。操作被拒绝时会抛出 `VeltoError`，其中包含 `code`、`message`，以及引擎提供的 `revision`（如有）。并发调用在同一条连接上依次执行。建立连接和每个已发送的请求分别计时，默认超时时间均为 8 秒。建立连接后，仅普通连接保留 30 秒空闲读取超时。超时、断连或回复格式错误会停止队列。若写入结果未知，请重新连接并读取当前状态，再决定是否重试。客户端不会自动重试。

## 查询、预览与撤销

用 `(await client.listCapabilities()).query` 查看可查询的实体，包括 `media`、`clips`、`parameters`、`automation` 和共享曲线。`actions` 查询只列出向 MCP 公开的操作。用 `filter` 精确匹配，用 `fields` 选择列。分页时传入 `offset`，并将 `limit` 设为 1 至 500。如果翻页时修订号发生变化，请重新查询工程。`getContext` 始终返回修订号。没有窗口时请显式传入 `selection`。

调用 `getContext({ fields: ["graph"] })` 查看路由。只要 `graph` 不为 `null`，就一定包含 `channel_levels`，其中按依赖层级列出各层相互独立的通道节点 ID。

用 `client.getParameter(address, beat)` 读取指定工程拍位置的曲线值。省略 `beat` 可获取基础值。将 `set_parameter` 和 `edit_automation` 放入同一批次即可一起预览和提交。

用 `client.convertTime({ bar: 2, beat_in_bar: 3 })` 查询从 1 起算的小节与拍位。也可单独传入从 0 起算的 `beat`、`seconds` 或 `frame`，用 `sample_rate` 指定帧换算的采样率。返回结果包含该位置的四分音符数、速度和拍号。一个 `edit_time_map` 事务可以同时修改速度和拍号，提交前可从预览中读取 `project.time_map`。

用 `client.editTimeMap(revision, options)` 同时设置初始拍号和拍号变化，整次修改可一次撤销。可在至少有三小节且第 3 小节没有拍号变化的工程中试用以下示例。前两小节从第 1、3、5 拍开始分组，独立设置的重音落在第 1、4、6 拍。从第 3 小节起，每三拍一组，重音跟随这两组节拍。

```js
const { revision } = await client.get();
await client.editTimeMap(revision, {
  initial_meter: { meter: [7, 8], groups: [2, 2, 3], accents: [3, 2, 2] },
  changes: [{ action: "add", id: "compound", bar: 3, meter: [6, 8], groups: [3, 3] }],
});
const { groups, accents } = await client.convertTime({ bar: 3 });
```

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
  if (saved.changed) {
    const id = saved.status.undo_id;
    if (id === null) throw new Error("The edit was applied but no undo step is available");
    await client.undo(saved.revision, id);
  }
}
```

本例使用直连会话，事务 ID 可省略。`redo` 接受 `undo` 返回的修订号。遇到 `conflict` 时，请获取当前文档和 ID，协调变更后重新预览。

只读检查草稿时，先调用 `client.sourceLanguage({ method: "initialize" })` 查看大小限制。使用 `open`、`change` 或 `diagnostics` 时，发送完整的 `source` 字符串和草稿的 `version`，丢弃旧版本的回复。使用 `completion` 或 `hover` 时，还要传入以 UTF-8 字节计的 `offset`。例如，JavaScript 光标索引位于字符边界时，可以用 `Buffer.byteLength(source.slice(0, cursor), "utf8")` 换算。引擎返回左闭右开的字节区间，行号从 1 开始。这些调用不会打开文件或修改工程。

`undo`、`redo` 和 `undoChange` 成功时，回复包含 `history.id`、`history.redo` 和 `history.edit`。可用其中记录的操作和最多四个目标样例生成提示。工程历史通过 `status.undo_id` 和 `status.redo_id` 提供栈顶标识，相应栈为空时值为 null。桌面端的网格和时间吸附步骤只保留在该桌面会话中。

用 `await client.listPlugins()` 读取[插件列表](plugin-discovery.zh.md)。JavaScript 客户端无法启动或取消原生扫描。`busy` 为真时，模块列表为空。请轮询至空闲，再检查 `discovered` 和列表的 `error`。可通过各模块的 `module.scan?.outcome` 读取最近一次原生扫描的结果。旧记录中的 `stage`、`elapsed_ms`、`limit_ms` 或 `declared_io` 可能为 null。用 `module.scan?.declared_io?.inputs ?? null` 可保留零输入声道的声明。若 `module.error` 有值，该模块的类仅供显示。

调用 `listPluginDevices()` 查看[离线设备和保留的预设](plugin-history.zh.md)。将返回的修订号和一项变更传给 `editPluginDevice(revision, change)`。要预览，请在 `previewTransaction` 中单独传入一条 `edit_plugin_device`。指定 `new_instance` 即可在预览和提交时使用相同的 ID。这些调用都不会加载插件或打开编辑器。 Windows x64 的 VST2 设备使用 `format: "vst2"`，`class_id` 取自查找结果中的八位十六进制标识。VST2 参数地址末尾为 `vst2_` 加十进制参数索引。 通过 `editPluginDevice(revision, {action: "annotate", instance})` 可将匹配的目录名称写入已有设备旁的注释。浏览源码不会改写文件。

调用 `listPluginHosts()` 读取[宿主状态](plugin-host.zh.md)。启动期间可查看 `busy` 和 `error`。`hosts` 中每个运行组都列出实例详情，`failed` 中每个故障组都列出实例 ID 和降级方式 `dry` 或 `silence`。在 `inactive` 中查看已启用却没有工作进程的设备。运行中的实例会报告尾音帧数 `tail_frames`、含归一化启动值的 `parameters` 和 `state_history`。只有 `notified_gestures` 支持保存已验证的原生手势。若 `can_save_state` 为真，桌面检查器或本机 CLI 可以把未收到手势通知的更改保存为一份快照。请在桌面检查器或本机 CLI 中申请启动。JavaScript 客户端不提供宿主或原生编辑器控制操作。

通过 `(await client.listPluginHosts()).formats.vst2` 判断宿主是否可用。即使宿主不可用，能力目录也始终包含 `plugin_hosts.formats.vst2` 和 `plugin_parameters.vst2_automation`。

要查询离线参数，可使用 `query("parameters", { filter: { instance_id: "fx" } })`。编辑前请核对各行的 `type`、`writable` 和取值限制。将该行的 `plugin:<instance>:<key>` 地址传给 `getParameter` 或 `setParameter`，不要传入拍位。曲线值由按顺序排列的 `{ id, x, y }` 点组成。

使用已明确绑定的[宿主适配器](adapters.zh.md)时，按 `value_source: "host_controller"` 筛选映射控件。核对 `plugin_version`、`generation` 和 `normalized_value`，宿主重启后重新查询。只有状态历史经过验证时才能写入映射控件。

## 录制与分页读取素材

一遍录制从头到尾使用同一条连接。通过 `client.get()` 读取工程 ID、修订号和已选输入。要跟随共享播放头，可调用 `client.midiRecording({ action: "start", project_id, revision, targets, count_in_beats: 2, follow_transport: true })`。每个目标指定轨道和片段实例 UID。此模式下省略 `beat` 和时间戳。要使用独立时钟，传入 `beat` 并省略 `follow_transport`。通过 `midiInput` 发送实时消息。实时输入可能发声或控制已授权的输出。

通过 `midiRecording({ action: "status" })` 检查 `active`。录制期间，`waiting` 表示播放尚未开始或已暂停。演奏前查看 `count_in_remaining`。当 `ready` 为真时，用原修订号和 `{ action: "stop", project_id, revision, take_id }` 保存，或用 `{ action: "cancel", take_id }` 丢弃。不需要实时输入时，可[批量提交 MIDI](midi-recording.zh.md)，可选的 `loop_range` 是以拍为单位的左闭右开区间。总时长和各事件时间均以微秒计，包含预备拍。

要[录制音频](devices.zh.md)，先检查 `audioRecording({ action: "status" })` 和本机输入授权。用 `setAudioInput({ armed: true, input, track })` 明确准备已选输入。向 `audioRecording` 传入 `{ action: "start", project_id, revision, input, track, beat, count_in_beats }`。两种录制均可设置 0 到 32 拍的预备拍。保存时向 `stop` 传入返回的字符串 `take_id` 和原修订号，取消时向 `cancel` 只传该 ID。结束后用 `setAudioInput({ armed: false })` 解除准备。

用 `readMediaPeaks(revision, { clip_uid, start, end, columns, media_generation })` 按工程拍读取可见区间。修订号和素材加载版本取自同一次 `get()`。分页时保持两者及区间不变，将每个非空的 `next_offset` 作为下一页的 `offset`。每页最多包含 1,024 对有符号的最小值和最大值。出现冲突时丢弃已有页面，重新读取两个版本。未准备的素材返回空页和 `prepared: false`。读取操作不会加载文件。

## 导入共享曲线

向 `previewCurveImport` 传入内联文本、允许访问的文件路径或数值对。要提取 [PNG 轮廓](curve-io.zh.md)，传入 `input: { format: "png", path: "profile.png" }`。可通过 `options.png` 设置透明度阈值、RGB 颜色、容差或只保留最大轮廓。PNG 仅支持文件输入。工程时间以拍为单位。下面的示例把同一条曲线映射到 Sketch 副本中 `keys` 轨道的两个控制器，仅预览改动。

```js
const plan = await client.previewCurveImport({
  input: { format: "points", points: [[0, 0], [1, 1]] },
  options: { start: 0, length: 4 },
  targets: [
    { target: "midi:keys:1:cc:1", from: 20, to: 110 },
    { target: "midi:keys:1:cc:11", from: 45, to: 125 },
  ],
});
const edits = [{ op: "edit_curves", changes: plan.changes }];
const preview = await client.previewTransaction(plan.revision, edits);
```

审阅预览后，用 `client.transaction(plan.revision, edits)` 提交，整批操作可一次撤销。若期间出现其他编辑，请根据新状态重新预览导入。调用 `exportCurve({ source: plan.paths[0].source, format: "preset" })` 可在提交前获取能重复使用的预设文本。提供路径会另写文件，不进入工程历史。

使用 `previewCurveTransform` 可[预览量化、重采样或阶梯化](curve-io.zh.md)。查询 `curve_presets` 可列出已保存的[变换链](curve-links.zh.md)。使用 `sampleCurve` 读取单个音符实例的表情时同时传入 `beat` 和 `note_id`，读取力度时只传 `note_id`。如需仅将 MIDI 控制事件添加到已有轨道，调用 `importMidiControls(revision, path, track, { channel: 1, beat: 0 })`。此操作会立即提交，保留原有音符和速度映射。

## 编辑共享素材并保留原文件

撤销导入后，资源池仍保留原 ID。使用 `client.query("resources", { filter: { id: "media:take" } })` 查看引用和保留的版本。将查询返回的修订号和资源 ID 传给 `client.reuseResource(revision, id, { version })` 可恢复素材源。同时传入 `track` 和以工程拍数表示的 `start`，可在同一次编辑中放置片段。使用 `client.protectResource(revision, id, true)` 可在手动清理时保护该资源。更改保护标记会推进修订号，独立于工程撤销历史。

素材重新链接后，可用 `recording_version` 匹配 `media_versions[].version`，找到原始录音及其声明的采样帧范围。`recording` 只描述当前版本。查询插件时，`listPluginDevices()` 会为已放置和未放置的实例返回 `preset` 和 `preset_version`。设备没有保存状态时，两项均为空。资源引用不授予文件访问或插件运行权限。

按上文步骤启动新的引擎，这次从 `.\examples\Media.veltopack` 复制临时工程包。[Media](../examples/Media.veltopack) 中的两条轨道上各有一个名为 `take` 的片段，都引用 `voice`。包内的 `Media/voice.wav` 是一份静音占位文件。在第二个终端运行[素材示例](../examples/javascript/media.mjs)。每条命令都预览一次事务，不修改工程。

```powershell
node .\examples\javascript\media.mjs 47352 trim
node .\examples\javascript\media.mjs 47352 split
node .\examples\javascript\media.mjs 47352 trim-fade
node .\examples\javascript\media.mjs 47352 split-gain
node .\examples\javascript\media.mjs 47352 warp
```

- `trim` 让每个选中的素材片段只保留与工程拍位 [1, 7) 重叠的部分，跳过 MIDI 片段。`trim-fade` 还会为裁剪后的每个片段设置 0.05 秒的淡入和淡出。
- `split` 在第 4 拍处分割 `lead:take`，再将左段复制到第 12 拍。左段保留原 UID，右段和副本各有独立的 UID，三者共享同一素材源。`split-gain` 只把副本的增益设为 −6 dB。
- `warp` 将四秒片段的输出时长设为六秒，指定变调 −3 个半音，并把源区间的中点固定在工程第 5 拍。在已提交的结果上再次调用 `previewWarp` 会更新 ID 为 `midpoint` 的锚点。
- 带处理参数的示例会先检查引擎的 `describe()` 目录。缺少字段时会在预览前停止。可从 `tools` 查看操作名称，从 `inputSchema.properties` 查看支持的字段。

在已保存的工程中调用 `client.convertTime({ clip: "lead:take", beat: 5 })`，可读取 `local_seconds`、绝对源秒数 `source_seconds` 和 `source_frame`（本例未声明帧数，返回 null）。在 `WarpPoint` 和 `WarpEdit` 中，`source_seconds` 表示从播放起点起经过的源秒数。要指定绝对坐标，可在 `warp_edit` 中使用 `beat` 和 `source_frame`。范围和冲突规则参见[音高、时间拉伸与 Warp 锚点](guide.zh.md)。

请把工程 ID 与素材源 `id`、片段实例 `uid` 一起保存。需要跨会话保存引用时，先持久化临时工程 ID。查询 `media` 可读取声明的 `duration_seconds`，其值可能为 null。仅在工程已声明且引擎已返回时使用 `sample_rate` 和 `frames`。传给 `convertTime` 的采样率只用于帧换算。`checkMedia` 检查文件是否可用，不解码文件。省略 ID 可检查所有引用。请在事务之外调用它。

```js
const { revision, items: [source] } = await client.query("media", { filter: { id: "voice" } });
if (!source) throw new Error("Missing voice reference");
const uses = await client.query("clips", { filter: { media_id: source.id } });
if (uses.revision !== revision) throw new Error("Refresh the references");
console.log(source, uses.items, await client.checkMedia(revision, source.id));
```

使用 `client.prepareMedia(revision, options)` 前，先在 `describe()` 中查找 `prepare_media`。管理工程包内自行生成的素材无需通过 CLI 授权目录。访问外部原件时，请用引擎的 `--media-dir` 或启动脚本的 `-MediaDir` 授权相应目录。核对素材后再请求加载。原样传入查询返回的 `path`，也可用 `fingerprint` 指定小写的 SHA-256 指纹。示例 WAV 文件包含 12 秒的静音。

```js
async function prepareReviewedSource(client, revision, { id, path }, fingerprint) {
  const { tools } = await client.describe();
  if (!tools.some(tool => tool.name === "prepare_media")) {
    throw new Error("Media preparation unavailable");
  }
  return client.prepareMedia(revision, { action: "load", id, path, fingerprint });
}
```

返回值包含 `revision`、`id`、`prepared`，还可能包含 `frames`、`sample_rate` 和 `fingerprint`。调用 `client.prepareMedia(revision, { action: "unload", id: source.id })` 可释放素材。这些会话操作不进入事务和撤销历史。通过 `media` 查询行的 `prepared` 字段读取准备状态。其他客户端可在不改变工程修订号的情况下更改此状态。使用 `editMedia(revision, { action: "relink", id: source.id, path })` 更改所有实例共用的已保存路径，然后重新查询。

`media` 的完整查询行必含布尔字段 `prepared`。`clips` 的完整查询行必含 `source_frames`、`output_seconds` 和 `unsupported_processing`。MIDI 片段的这三个字段均为 `null`。对于素材片段，`source_frames` 表示半开区间 `[start, end)`，未声明源帧边界时为 `null`。`output_seconds` 表示拉伸后的时长，单位为秒。使用 `fields` 时，请明确列出需要的字段。

原生媒体支持[独立变调、时间伸缩和 Warp](media-stretch.zh.md)。在 `client.query("clips")` 的结果中，合法媒体片段返回 `unsupported_processing: []`。请在 `client.query("media")` 返回的素材源上另查 `prepared`。ARA 绑定即使旁通仍有自身限制。

在 `client.query("tracks")` 的返回值中，通过 `items[].versions` 查找当前[版本](track-versions.zh.md)，通过 `items[].midi_channel` 读取轨道通道。采用隐式 `main` 版本时，版本列表为空。对[音符表情曲线](note-expression.zh.md)采样时提供 `address`、`beat` 和 `note_id`。`macro:<id>` 处的[参数宏](parameter-macros.zh.md)接受 `0..1` 的基础值，不接受 `beat` 或 `record_at`。宏编辑必须单独提交事务。

在片段查询结果中，MIDI 片段的 `media` 和 `media_id` 为 null，素材片段的 `pattern` 为 null。`get()` 和预览返回的工程会省略相应字段。通过 `clip.media` 的 `source`、`offset_seconds` 和 `duration_seconds` 读取源区间。编辑片段实例时传入 `track` 和 `clip: uid`。例如，`slip` 接受绝对源偏移量，时间线上的位置和长度保持不变。素材源已声明帧边界时，可用 `offset_frames` 或 `duration_frames` 替换对应的秒数字段。包络点使用片段内的相对秒数和 dB。

订阅 `media` 跟踪素材源变化，订阅 `clip` 跟踪实例变化。`media` 事件不包含路径，工作进程需要 `project.read` 权限才能读取。事件可能只列出部分 ID，发生变化后请重新查询。

下面的示例会**写入副本并撤销整批编辑**。要读取窗口选区，可调用 `getContext({ window, fields: ["selection"] })`，将解析出的片段 UID 和范围与该次修订号一起保留。

```js
const { previewTrim } = await import("./examples/javascript/media.mjs");
const selection = { tracks: ["lead", "double"], range: { start: 1, end: 7 } };
const { subscription } = await client.subscribeEvents({ topics: ["media", "clip"] });
try {
  const { edits, preview } = await previewTrim(client, selection, 0.05);
  if (preview.changed) {
    const saved = await client.transaction(preview.revision, edits);
    if (saved.changed) {
      const id = saved.status.undo_id;
      if (id === null) throw new Error("The edit was applied but no undo step is available");
      await client.undo(saved.revision, id);
    }
  }
  console.log(await client.getChanges({ subscription }));
} finally {
  await client.unsubscribeEvents(subscription);
}
```

`editMedia(revision, options)`、`editClip(revision, options)` 和 `setParameter(revision, address, value, recordAt?)` 会立即写入。要一步撤销，请把 `edit_media`、`edit_clip` 和 `set_parameter` 放在同一个 `edits` 数组中。可以在同一批次里添加素材源并用 `media_id` 放置它。用 `query("parameters")` 查找地址，用 `getParameter` 读取参数。片段增益的地址为 `clip:<uid>:gain_db`。写入前检查 `writable` 和 `automatable`。使用 `record_at` 或 `edit_automation` 按工程拍位写入增益自动化点。 要导入授权的外部文件，可直接调用 `editMedia`，指定 `action: "add"`，还可传入 `placement: { track: "keys", start: 4 }`。批处理只能引用已有包成员。

可用 `{ clip: uid }` 筛选 `parameters` 或 `automation`。设置淡化形状时，从参数的 `choices` 中选一个值传给 `setParameter`。设置 `envelope` 时传入按时间排列的点数组，传入 `[]` 可清空包络。落在裁剪范围之外的点会保留相对时间 `seconds`，工程拍位 `beat` 为 null。交叉淡化和共享曲线目标见[操作指南](guide.zh.md)。

直接调用使用本机会话的权限。已注册的 Python 工作进程需要 `project.read` 读取素材源、`selection.read` 读取选区、`project.write` 提交编辑。调用 `velto.check_media` 需要 `media.read`、`project.read` 和 `actions.invoke` 三项权限。检查结果见已完成任务的 `media.items`。SDK 和 MCP 都不接受提交到引擎执行的 JavaScript 代码。

要[合并片段](guide.zh.md)，先准备好素材，确认所选媒体片段都在同一轨道上且完整落在指定拍区间内。单独提交任务。稍后用返回的 ID 在 `(await client.get()).status.exports` 中查找该任务。读取 `consolidation.clip_uid` 前，请同时检查 `state` 和 `consolidation.committed_revision`。如果其他客户端保存了编辑，即使 WAV 已生成，`consolidation.error` 也可能报告替换错误。 成功替换后，准备好的副本会随工程包保存。

```js
const { jobs: [jobId] } = await client.consolidate(revision, {
  clips: ["voice:a", "voice:b"], start: 0, end: 8, path: "takes/joined.wav",
});
```

在直连会话中，对[内置乐器](guide.zh.md)调用 `client.freezeTrack(revision, { track: "keys" })`。按合并片段时的任务字段跟踪进度。成功后会将待保存改动和生成的 WAV 一并写入工程包并准备新素材。将最新修订号传给 `client.thawTrack(revision, "keys")` 可恢复乐器。素材资源及文件会保留。解冻后请保存工程包。在受管会话中，需由经验证的桌面发起冻结，草稿须另行提交。

## 保存便携工程包

在事务之外调用 `client.packProject` 新建[工程包](project-packages.zh.md)。请选择工程包工作目录外尚未使用的绝对路径。用 `copy` 生成便携文件，或用 `symlink` 链接外部原件。请授权访问外部素材，包括保留的旧版本。可以用无需外部音频的 Sketch 副本试用。

请先核对路径和总字节数，再调用 `await save()`。预览不会写入文件。确认后会返回新工程的 ID 和工程包路径，原工程保持打开。

```js
const { revision } = await client.get();
const { resolve } = await import("node:path");
const options = { path: resolve("Road copy.veltopack"), media_mode: "copy" };
const plan = await client.packProject(revision, options);
console.log(plan.project, plan.media_bytes, plan.files);
const save = () => client.packProject(revision, { ...options, preview_id: plan.preview_id });
```

若源码、资源池或文件有变动，请重新预览。收集大量文件可能超过默认的八秒超时，可用 `connect({ timeoutMs: 300000 })` 延长等待时间。遇到超时时，先检查目标路径再重试。脚本任务完成后可在 `collection` 中读取相同的结果。

只有在需要导出归档目录时才使用 `client.collectProject`。传入尚未使用的目录路径，按同样的步骤预览和确认。目录中的 `project.velto` 是内部文本，目录和该文件都不能作为工程打开。

## 查看可用操作并跟踪任务

`listActions()` 返回本机操作目录，包括未向 MCP 公开的操作。检查 `error` 了解清单加载错误，通过 `describeAction(id)` 查看 `inputSchema`、`when` 和权限。内置操作和宏直接返回操作结果。调用脚本时，第二个参数传入 `{ arguments, selection, revision }`，使用查询选区时获得的修订号。默认调用来源是 `node`。

按工程和轨道 ID 读取 `status.levels`。[电平表复位](level-meters.zh.md)动作需要 `transport.write`。省略 `track` 即可复位主输出。导出时查看 `status.exports[].loudness` 和 `realtime`。等任务进入 `completed` 再使用文件。[实时导出](realtime-export.zh.md)要求活动设备、原连接和所需授权持续有效。

显示信任信息前先检查 `(await client.listCapabilities()).plugin_trust.supported`。如果已安装的 TypeScript 声明缺少该字段，请读取运行时返回值。信任和撤销信任由经验证的桌面处理。脚本不能为[冻结](hosted-freeze.zh.md)请求原生宿主，不能配置[分离](separation.zh.md)，也不能读取其他连接的[重链预览](batch-relink.zh.md)或私有 MIDI 输入。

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

## 读取与编辑键鼠预设

`client.getKeymaps()` 返回当前基础预设的 ID、预设目录，以及 `preview.keys` 中生效的基础绑定。传入 `{ id }` 可预览已保存的预设，传入 `{ preset }` 可校验并预览内联的 schema 1 预设。两种操作都保留原有本地设置。应用更改前，请按绑定 ID 检查 `preview.added`、`changed`、`removed`、`sources` 和 `conflicts`。`conditional` 冲突条目标出条件不同、需要检查的绑定。设定 `flatten: true` 可在 `preset` 中取得包含继承绑定的独立导出。

用 `key` 反查由引擎规范化后的完整组合键。用 `command` 或 `binding` 精确匹配命令或稳定的绑定 ID。这些筛选条件可以组合使用，缩小 `preview.keys` 和 `unavailable` 的范围。反查按原顺序保留所有匹配项，包括 `when` 条件不同的绑定。`unavailable` 列出引擎当前无法解析或校验的绑定 ID，包括引用未知命令的绑定。这些引用会作为数据保留。预览、保存或切换预设均不会授予操作权限或调用命令。

```js
const byKey = await client.getKeymaps({ key: "Ctrl+K Ctrl+T" });
const byCommand = await client.getKeymaps({ command: "velto.tap_tempo" });
const preset = {
  schema: 1, id: "my-shortcuts", version: 1, name: "My shortcuts",
  keys: [{ id: "tap-tempo", key: "Ctrl+K Ctrl+T", command: "velto.tap_tempo", when: "" }],
};
const plan = await client.getKeymaps({ preset });
console.log(byKey.preview.keys, byCommand.preview.keys, plan.preview, plan.unavailable);
```

确认设置版本为字符串后，调用 `client.setKeymap(plan.settings_version, { action: "save", preset })` 保存已检查的预设定义。下次写入时使用返回的版本。`switch` 接受目标预设的 `id`。预览和切换时使用相同的 `keep_switches` 选项。`clone` 接受源预设的 `id`、新的 `new_id` 和 `name`。`rename` 接受预设的 `id` 和新的 `name`。

`replace` 接受当前基础键位表的完整有序 `keys` 列表。先读取未经筛选的列表，并保留未修改绑定的 `id`、`key`、`command` 和 `when`。传入 `{ action: "replace", keys: [] }` 可显式清空列表，并在重启后保留空列表。用 `{ action: "reset", binding: id }` 按 ID 撤销一项本地键盘覆盖。省略 `binding` 默认只重置键盘修改。用 `{ action: "reset", scope: "both" }` 同时重置键盘和鼠标修改。

`active` 是键盘预设 ID，`active_mouse` 是鼠标预设 ID。应用前可查看 `mouse_preview.keys`、`mouse_preview.conflicts`、`mouse_preview.sources` 和 `mouse_unavailable`。在 schema 1 的定义中，省略 `mouse` 可继承手势，没有基础预设时保留原有手势。显式传入 `mouse: []` 会清空手势。导入预设不会授予脚本权限。

若要保留现有键盘布局，请先预览鼠标手势，再用 `scope: "mouse"` 只应用鼠标部分。用 `scope: "keyboard"` 可保留鼠标手势，用 `scope: "both"` 可同时应用两者。修改手势时，用 `{ action: "replace_mouse", mouse }` 传入完整有序列表。用 `{ action: "reset", scope: "mouse", binding: id }` 可还原一条继承的绑定。

不透明的 `settings_version` 用于保护本地设置写入，独立于工程修订号和撤销历史。若其值为 `null`，请在编辑前检查 `client.get()` 返回的 `settings_error`。遇到 `conflict` 或提示有外部修改的设置错误时，请刷新设置并重新检查更改。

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

构建引擎后，在仓库根目录运行[连接测试](../tools/velto-js/client.test.mjs)和[无界面测试](../tools/velto-js/engine.test.mjs)。连接测试模拟工作区选择、撤销目标校验、提案版本和快照操作的 WebSocket 回包，包括冲突和拒绝请求的情况。无界面测试使用临时工程副本、独立设置文件和空闲的回环端口启动普通会话引擎。只有任务测试要求 `PATH` 中有 Python。如果已安装 TypeScript，可运行 `tsc --strict --noEmit --module nodenext tools/velto-js/types.test.mts` 检查[类型示例](../tools/velto-js/types.test.mts)。

```powershell
node --test tools/velto-js/client.test.mjs tools/velto-js/engine.test.mjs
```

要核对各客户端的素材编辑结果，请确保 `PATH` 中有 Node.js 和 Python，再运行[素材测试](../tools/media_tests.py)。测试使用 [Media.veltopack](../examples/Media.veltopack) 的临时副本、声明的帧范围和占位字节。测试会将 JavaScript 预览与 CLI 和 MCP 的结果进行比较，检查已注册 Python Action 的权限，并在同一引擎上运行 [TypeScript 客户端测试](../tools/velto-js/media.mts)。加上 `--gui` 后，测试还会在无窗口的检查器中点击**预览**和**应用**，再通过 CLI 撤销整批编辑。

```powershell
cargo build --locked -j 1 -p velto-engine -p velto
python tools/media_tests.py --gui
```
