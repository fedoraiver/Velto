# Reading session events

English | [中文](events.zh.md)

[User guide](guide.md) · [Automation](automation.md)

Use events to decide what to read again. For example, a note editor can refresh once for a transaction that affects many notes. Reading, subscribing and cancelling leave the project revision and undo history unchanged. A committed batch still creates one undo step.

## Watch changes from the CLI or MCP

Start an engine on a project copy as described in [Automation](automation.md). Use the same port in a second PowerShell terminal. Run the example and edit the copy while it polls. MCP uses the same operation names and JSON arguments.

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

- For a snapshot followed by updates, call `get` and pass its `cursor` as `since` to `get_changes`. Use the returned `cursor` for each subsequent page, including empty pages. A project `revision` is only for version checks. In `sync`, `since` still means a project revision.
- For a subscription, call `subscribe_events` and keep its `subscription` number. It starts at the current cursor. Poll with that number alone or add `topics` and `limit`. Supplying both `since` and `subscription` fails. Release the number with `unsubscribe_events` through the same interface. The engine holds up to 128 subscriptions.
- Omit `topics` for all topics or supply a nonempty list from `list_capabilities`. Poll filters narrow the subscription. Skipped events advance the cursor. Set `exclude_origin` to an exact origin such as an Action ID to avoid reacting to its changes. The default page size is 100 events. You can request 1 to 500 per page.
- `min_interval_ms` defaults to 0 and is capped at 60,000 milliseconds. An early poll returns `rate_limited: true`, no events and the unchanged cursor. Wait for the interval before polling again.

## Read one change

```json
{"seq":42,"change_id":41,"source":"cli","origin":"user.edit_notes","operation":"execute_action","topic":"note","data":{"revision":101,"ids":["keys:a:lead"],"source_ids":["one:lead"],"count":1,"more":false}}
```

`seq` orders records within this engine session. `change_id` links the events from one operation, including asynchronous results. They can span pages and interleave with other changes. Match the ID against a changed project's command reply, a script job or a successful export request. `source` identifies the initiating client (`cli`, `mcp`, `gui`, `node` or `client`), `external` for a watched file, or `engine`. `origin` is the Action ID when invoked through `execute_action`, otherwise the source. These labels support tracing and filtering. They cannot authenticate a caller.

| Topic | When to refresh |
| --- | --- |
| `project` | The engine installed a revision. Check `data.state` for `valid`, `invalid` or `unreadable`. On a bad external save, read the diagnostic from `get`. The last valid arrangement remains available if one exists. |
| `track`, `media`, `clip`, `note` | A successful install changed tracks, media references, clip placements or settings, or note instances. Each affected topic reports `count` and up to 16 added, changed or removed `ids`. If `more` is true, refresh the whole set. Use track IDs, media IDs, clip `uid` values and note occurrence IDs with `query`. Media events omit file paths. Each note ID has a matching entry in `source_ids` for the underlying pattern note, even after deletion. Preview and rejected edits emit no project changes. |
| `selection`, `focus` | Shared track or clip selection changed, or a desktop window reported a selection or focus transition. Window selections include a note count and up to 16 note IDs. Use `get_context` for that window. |
| `action`, `ui`, `registry` | An Action is `running`, `completed`, `failed` or `cancelled`, a script requested a desktop change, or the approved catalog changed. Use `get_actions_status` for authorized job details. |
| `export` | Each accepted audio export reports `format`, `bit_depth` and `queued`, followed by `completed`, `cancelled` or `failed` for the original snapshot. Match `id` and `attempt` against `status.exports` for progress. Rejected requests report `failed`. Synchronous MIDI export reports its final state. |
| `transport`, `settings` | A transport or settings command succeeded. Read `status` or `get_settings` for current values. |

## Recover from a gap

The engine retains the last 512 records in memory. `oldest` and `latest` bound the retained history. While `cursor` is below `latest`, more records may remain. Check `truncated` before processing a page, even when filtering by topic. On a gap, discard the partial page, release any subscription, refresh via `get` and resume with `since` set to that snapshot's `cursor`. Refresh window context or job status separately if needed. Start with a fresh snapshot after an engine restart. A future cursor or an unknown subscription returns `invalid`.

## Read events in a trusted Python Action

Review the script and pin its digest in the [local manifest](automation.md). The following read-only example needs only `events.read`. Invoke it explicitly and edit the project while it waits. Polling ends when it sees a matching event or exhausts ten attempts.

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

`ctx.events.cursor` marks the invocation snapshot. Both `ctx.events.read(topics=["note"])` and `ctx.events.subscribe()` default to that cursor. Both accept `since` and `exclude_origin`. A subscription keeps a local cursor until `cancel()` or the end of its `with` block. Choose a page limit between 1 and 32 events. Event pages, time conversions, curve samples, parameter reads and resource queries share a limit of 64 reads per job within its configured timeout. The engine excludes the script's own Action ID. Events never start a script. Cancellation, timeout or revoked approval prevents pending edits from committing.

Without `events.read`, the context has no event reader. Details require `project.read`, `selection.read`, `ui.read` or `transport.read` for their respective topics. MCP and scripts cannot see private Action or UI events. Other changes from those Actions show `private` as their origin. Event pages omit code, arguments, logs, error text and script results. Only run trusted code because Python retains your operating system account's access.

A page can describe a newer revision than the immutable context. A read-only observer may return that page. To edit after a revision change or recover after truncation, invoke the Action again with a fresh snapshot. The engine checks edits against the original revision.
