# 读取会话事件

[English](events.md) | 中文

[用户手册](guide.zh.md) · [脚本与自动化](automation.zh.md)

事件可以帮助客户端判断哪些数据需要重新读取。例如，一次事务修改了多个音符，音符编辑器只需刷新一次。读取、订阅和取消订阅都不会改变工程版本或撤销历史。整批编辑提交后仍只产生一次撤销记录。

## 通过 CLI 或 MCP 监听变更

按[脚本与自动化](automation.zh.md)的说明，用工程副本启动引擎。在另一个 PowerShell 终端使用相同端口。运行以下示例，在轮询期间编辑副本。MCP 使用相同的操作名和 JSON 参数。

```powershell
$cli = '.\target\debug\velto-cli.exe'
$port = 47352
$request = '{"topics":["project","note"],"min_interval_ms":200}'
$reply = $request | & $cli --port $port subscribe_events - | ConvertFrom-Json
if (!$reply.ok) { throw $reply.error }
$sub = @{subscription = $reply.result.subscription} | ConvertTo-Json -Compress
try {
    1..10 | ForEach-Object {
        Start-Sleep -Milliseconds 250
        $page = $sub | & $cli --port $port get_changes - | ConvertFrom-Json
        if (!$page.ok) { throw $page.error }
        if ($page.result.truncated) {
            $fresh = & $cli --port $port get | ConvertFrom-Json
            if (!$fresh.ok) { throw $fresh.error }
            $fresh.result
            throw "History gap. Resume with get_changes using the new cursor."
        }
        $page.result.events
    }
} finally {
    $sub | & $cli --port $port unsubscribe_events -
}
```

- 如果需要先读快照再接收更新，先调用 `get`，将返回的 `cursor` 作为 `get_changes` 的 `since`。每次读取下一页时都使用上一页的 `cursor`，即使上一页为空。工程版本号 `revision` 只用于版本检查。对 `sync` 而言，`since` 仍表示工程版本号。
- 如果需要订阅，调用 `subscribe_events`，保存返回的 `subscription` 编号。订阅从当前游标开始。轮询时可只传编号，也可附加 `topics` 和 `limit`。同时传入 `since` 和 `subscription` 会失败。用创建订阅的同一入口调用 `unsubscribe_events` 释放编号。引擎最多保留 128 个订阅。
- 省略 `topics` 可接收全部主题，也可从 `list_capabilities` 返回的主题中选取非空列表。轮询时附加的筛选条件会缩小订阅范围。跳过的事件也会推进游标。将 `exclude_origin` 设为具体来源，例如某个动作 ID，即可忽略该来源的变更。每页默认 100 条，可设为 1 至 500 条。
- `min_interval_ms` 默认为 0，上限为 60,000 毫秒。过早轮询会返回 `rate_limited: true` 和空事件列表，游标保持不变。请等到间隔结束后再轮询。

## 识别同一次变更

```json
{"seq":42,"change_id":41,"source":"cli","origin":"user.edit_notes","operation":"execute_action","topic":"note","data":{"revision":101,"ids":["keys:a:lead"],"source_ids":["one:lead"],"count":1,"more":false}}
```

`seq` 表示记录在本次引擎会话中的顺序。`change_id` 把同一次操作的所有事件关联起来，包括异步结果。这些事件可能跨页，也可能与其他变更交错出现。可将此 ID 与修改了工程的命令回包、脚本任务或成功受理的导出请求核对。`source` 表示发起客户端（`cli`、`mcp`、`gui`、`node` 或 `client`）、受监视文件的外部变更（`external`）或引擎自身（`engine`）。通过 `execute_action` 调用时，`origin` 是动作 ID，其余情况下与来源相同。这些标签用于追踪和筛选，无法验证调用方身份。

| 主题 | 何时刷新 |
| --- | --- |
| `project` | 引擎已切换到新修订版本。`data.state` 可能是 `valid`、`invalid` 或 `unreadable`。外部保存出错时，用 `get` 读取诊断。如果此前有有效编曲，仍可继续使用。 |
| `track`、`media`、`clip`、`note` | 新编曲改变了轨道、素材引用、片段位置或设置、音符实例。每个受影响的主题会报告总数 `count`，并在 `ids` 中列出最多 16 个新增、修改或删除的对象 ID。`more` 为真时应刷新整个集合。调用 `query` 时使用轨道 ID、素材 ID、片段 `uid` 和音符实例 ID。素材事件不含文件路径。`source_ids` 按相同顺序列出原音型中的音符 ID，即使实例已删除也能核对。预览和被拒绝的编辑不会产生工程变更事件。 |
| `selection`、`focus` | 共享的轨道或片段选区发生变化，或桌面窗口报告选区或焦点变化。窗口选区包括音符总数和最多 16 个音符 ID。用 `get_context` 读取该窗口的上下文。 |
| `action`、`ui`、`registry` | 动作状态变为 `running`、`completed`、`failed` 或 `cancelled`，脚本请求更改桌面界面，或已批准的动作目录发生变化。用 `get_actions_status` 查看有权访问的任务详情。 |
| `export` | 每次受理的音频导出先报告 `format`、`bit_depth` 和 `queued` 状态，再针对原始快照报告 `completed`、`cancelled` 或 `failed`。通过 `id` 和 `attempt` 在 `status.exports` 中查看进度。请求被拒绝时报告 `failed`。同步 MIDI 导出报告最终状态。 |
| `transport`、`settings` | 播放控制或设置命令执行成功。用 `status` 或 `get_settings` 读取当前值。 |

## 在事件缺失后恢复

引擎在内存中保留最近 512 条记录。`oldest` 和 `latest` 表示保留历史的起点和终点。`cursor` 小于 `latest` 时可能还有后续记录。处理每页前都要检查 `truncated`，即使已经按主题筛选。如果有缺失，丢弃不完整的页面，释放已有订阅，用 `get` 刷新，再将快照的 `cursor` 作为 `since` 继续读取。需要时另行刷新窗口上下文或任务状态。引擎重启后应重新取得快照。游标超前或订阅编号未知时返回 `invalid`。

## 在受信 Python 动作中读取事件

审查脚本，并在[本地清单](automation.zh.md)中固定脚本摘要。下面的只读示例只需 `events.read` 权限。显式调用该动作，并在等待期间编辑工程。发现匹配事件或尝试十次后，轮询结束。

```python
import time

def run(ctx):
    with ctx.events.subscribe(topics=["project", "note"], min_interval_ms=100) as sub:
        for _ in range(10):
            page = sub.poll(limit=8)
            if page.truncated:
                return {"refresh": True}
            if page.events:
                return [{"topic": e.topic, "change_id": e.change_id} for e in page.events]
            time.sleep(0.12)
    return []
```

`ctx.events.cursor` 表示调用时的快照游标。`ctx.events.read(topics=["note"])` 和 `ctx.events.subscribe()` 默认从这个游标开始，均可传入 `since` 和 `exclude_origin`。订阅在本地维护游标，直到调用 `cancel()` 或退出 `with` 块。每页的事件数上限可设为 1 至 32 条。每个任务在设定的超时时间内，事件分页读取、时间换算、曲线采样、参数读取和资源查询合计最多 64 次。引擎自动排除脚本自身的动作 ID。事件不会自动启动脚本。任务取消、超时或授权被撤销时，尚未提交的编辑不会生效。

没有 `events.read` 权限时，上下文不会提供事件读取接口。查看相应主题的详情还需要 `project.read`、`selection.read`、`ui.read` 或 `transport.read`。MCP 和脚本无法查看未公开动作的动作事件和界面事件。这些动作引起的其他变更会将来源显示为 `private`。事件页不包含代码、参数、日志、错误文本或脚本结果。Python 仍然拥有当前系统账户的访问权限，请只运行受信代码。

事件页描述的版本可能比不可变上下文更新。只读脚本可以直接返回该页。版本改变后如需编辑，或历史被截断后需要恢复，请使用新快照再次调用动作。引擎会按原始版本号校验编辑。
