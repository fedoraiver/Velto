# Collaborate on a managed project

English | [中文](collaboration.zh.md)

On Windows x64, you can keep two projects open and invite several local agents to work on one of them. The Manager finds sessions for your Windows account. Each project has its own engine, revision and undo history. Clients send edits directly to that engine. Within a project, everyone sees the same saved changes.

In this walkthrough, a reviewer proposes lowering the keys by 2 dB. A second agent can adjust the pad while you review the mix. Use a copy because accepted changes write to the open file.

## 1. Open a project in managed mode

From the repository root, run the [Windows launcher](../tools/Start-Velto.ps1) in PowerShell with `-Managed` explicitly. The system assigns a port. Leave out `-Port` and `--port`. The [user guide](guide.md) covers the separate fixed-port workflow.

```powershell
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $demo | Out-Null
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination $demo
.\tools\Start-Velto.ps1 -Managed -Project "$demo\Sketch.velto" -Settings "$demo\settings.json"
```

In **Sessions**, check the full path and choose **Copy session ID**. You can also list sessions from another terminal at the repository root. Use the matching executables in the same directory.

```powershell
.\target\use\velto.exe manage list_sessions
```

Find your copy in `result.sessions`. Each row includes `session_id`, the absolute `project` path, `port`, `pid`, `build` and `desktop`. Use the exact `session_id` wherever you see `SESSION` below. Always check the path, especially when two copies have the same filename.

## 2. Connect one client per agent

Choose one connection method for each agent. Keep it open through review. A client can bind to several projects using a separate socket for each. To add a second agent to the same project, start another client process.

**CLI.** Run `velto session --manager` with the executable installed by the launcher.

```powershell
.\target\use\velto.exe session --manager
```

Enter one JSON object per line in that process. Wait for each reply before continuing. Include `session_id` on every project command, even with only one project open.

```jsonl
{"op":"bind_session","session_id":"SESSION","actor":"Keys reviewer"}
{"op":"get","session_id":"SESSION"}
{"op":"list_participants","session_id":"SESSION"}
```

**MCP.** Configure the host to run `velto mcp --manager` over stdio. Use the absolute path to `target\use\velto.exe` and the arguments `["mcp","--manager"]`. Keep the same bridge process alive across calls. Before binding, `tools/list` offers the four management tools and `bind_session`. After binding, refresh `tools/list` before calling `get`. Use these `tools/call` parameters for the same sequence.

```jsonl
{"name":"bind_session","arguments":{"session_id":"SESSION","actor":"Keys reviewer"}}
{"name":"get","arguments":{"session_id":"SESSION"}}
{"name":"list_participants","arguments":{"session_id":"SESSION"}}
```

For later CLI examples, put `op` in `name` and every other field, including `session_id`, in `arguments`. Tool discovery alone grants no access.

**Direct WebSocket.** Connect to `ws://127.0.0.1:PORT/v1` using the port from the verified row. Send the same `bind_session` request first on each socket. The engine allows `describe` and `status` probes before binding. Once bound, the socket stays with that project. Omit the routing field `session_id` on subsequent engine requests, for example `{"op":"list_participants"}`.

## 3. Verify the participant and grant access

Check `session_id` and `project` in the binding result. The engine assigns a unique `actor_id`. The nonempty `actor` name is for display and can repeat. Each connection starts with `role: "read"`, `tracks: []` and `following: false`. Share the returned `actor_id` with the desktop user.

In **Sessions**, choose **Refresh participants** and match the ID. Choose **Edit access**, select **Propose edits** for the reviewer and click **Apply access**. For a second agent, check its own ID, select **Write selected tracks**, check only `pad` and apply.

| Role | What the participant can do |
| --- | --- |
| `read` | Inspect the project, proposals and recent changes. Return to this role to revoke editing access. |
| `propose` | Preview and submit supported edits for desktop review. An empty track list allows proposals across tracks. Submitting leaves the project unchanged. |
| `write` | Commit supported edits on explicitly listed track IDs. At least one existing ID is required. An edit to a shared pattern must cover every track that uses it. |

Only the desktop verified through the engine’s private pipe can issue a grant such as `{"op":"set_participant","actor_id":"ACTOR_ID","role":"write","tracks":["pad"]}`. An agent can check `result.participants` from `list_participants`. Even with write access, agents cannot grant access, switch the engine’s project, run scripts or plug-ins, open devices or read and write arbitrary files. Removing a track revokes its grant immediately. Losing the last scoped track or changing project ID reduces access to `read`. Recreating an ID cannot revive a grant.

Selection is independent by default. To inspect what the desktop user has selected, send `{"op":"follow_selection","session_id":"SESSION","follow":true}`. Send it again with `false` to resume independent selection. Following changes neither the revision nor the track grant.

## 4. Propose and review a change

In the reviewer’s `get` reply, check `result.document.file` and `result.document.error`. If there is an error, wait for a repair and read again. Use `result.revision` in place of `7`. In the [example](../examples/Sketch.velto), `keys` starts at −6 dB. The gain below is an absolute value.

```jsonl
{"op":"propose_transaction","session_id":"SESSION","revision":7,"title":"Lower keys to -8 dB","edits":[{"op":"set_track","track":"keys","gain":-8}]}
{"op":"list_proposals","session_id":"SESSION"}
```

Keep the author connected. On the verified desktop, open **Proposals**, refresh the list and choose **Review proposal**. Check that the diff changes only the gain on `keys` before choosing **Accept proposal** or **Reject proposal**.

Clients can inspect the author, `proposal_id`, `diff` and `stale` in `result.proposals`. Only the verified desktop can resolve the proposal. Its command to accept is `{"op":"resolve_proposal","revision":7,"proposal_id":"PROPOSAL_ID","accept":true}`. Use the current revision. Rejection with `accept: false` removes the proposal without a project undo step. Check `can_accept` separately. A proposal can have `stale: false` but `can_accept: false` after the author disconnects or loses access. A new connection using the same name cannot reclaim that identity.

Acceptance rechecks the author’s current access, project, revision, source and preview, then applies one transaction. If another edit has made the proposal stale, discard it, read the latest project and submit a fresh proposal. A saved review can survive a restart, but approval requires a proposal from the live session.

## 5. Commit an independent edit

The second agent can use `transaction` with the current revision for a strict write. If another change lands first, read again and review the batch. To allow unrelated changes between preview and commit, use `merge_transaction` instead. Start with the pad agent’s current revision in place of `8`.

```jsonl
{"op":"merge_transaction","session_id":"SESSION","revision":8,"preview":true,"edits":[{"op":"set_track","track":"pad","pan":0.2}]}
{"op":"merge_transaction","session_id":"SESSION","revision":8,"base":"BASE","edits":[{"op":"set_track","track":"pad","pan":0.2}]}
```

Review the first reply before sending the second line. Replace `BASE` with `result.base`. Keep the **original revision and identical ordered edits**. A gain change on `keys` can be independent of this pan change on `pad`. If a dependency changes or the engine cannot establish independence, `conflict` leaves the batch unapplied. Read again and preview afresh. A successful commit consumes the base.

## 6. Check history before undoing

Run `{"op":"list_changes","session_id":"SESSION"}`. In `result.changes`, find the `transaction_id`, `actor` and `revision`. Inspect `parameters`, `dependencies`, `blocked_by` and `can_undo`. For example, a later keys gain change can leave the earlier pad pan change reversible. Another edit to the same pan blocks it.

On the desktop, open **Selective undo** and choose **Undo this change** for an eligible gain or pan change. The desktop sends `{"op":"undo_change","revision":10,"transaction_id":"TRANSACTION_ID","actor":"ACTOR_ID"}` with the **current** revision and both identifiers from the chosen row. Omitting `actor` defaults to the caller. Selective undo records a new edit and preserves independent work. If unavailable, review the current mix before making a correction. Global undo can reverse someone else’s latest edit. `can_undo` reflects the current caller. Participants can undo only their own eligible changes within their current write scope.

On a persistent CLI or MCP bridge, `unbind_session` with the chosen `session_id` releases just that connection. To return, bind again and request any required track grants. Other projects remain connected.

## 7. Find, reopen or close a session

For management calls, use `velto manage` or send one JSON line on stdin to the matching `velto-engine.exe --manage`. It returns one line on stdout with `ok` and `result` on success, or `ok: false`, `code` and `error` on failure. For example, to list sessions directly from PowerShell, run the following command.

```powershell
'{"op":"list_sessions"}' | .\target\use\velto-engine.exe --manage
```

| Management request | When to use it |
| --- | --- |
| `{"op":"list_sessions"}` | Find the current IDs and paths, including after a timeout. |
| `{"op":"open_session","project":"C:\\Music\\Mix.velto","desktop":false,"media_dirs":[]}` | Open another project or reuse the same resolved file. The result is one session row. Set `desktop` to `true` to show its window. |
| `{"op":"show_session","session_id":"SESSION"}` | Open or focus the desktop for an existing session without joining as a participant. |
| `{"op":"close_session","session_id":"SESSION"}` | Request shutdown for everyone. Save drafts, finish active work, close the desktop and disconnect participants first. A busy session refuses to close. |

`open_session` requires an absolute project path and a `desktop` Boolean. Optional `create` defaults to `false`. Use `true` to create a missing `.velto` file in an existing directory. Optional `settings` takes an absolute `.json` path. `media_dirs` defaults to `[]`. Supply only absolute directories the user has approved. A different media directory list or an explicitly different settings file prevents reuse. Use `show_session` to return to an existing session with its current settings.

If a connection drops, check `list_sessions` and bind again. The new `actor_id` starts read-only even with the same display name. Verify the project and history before retrying a write whose outcome is unknown. Have the desktop user confirm the new ID and restore only the access still needed.

When finished, end the CLI input or stop the MCP bridge to release its connections. From a separate terminal, replace `SESSION` below and request closure. If you get `busy`, check `desktop`, `participants` and `active` in the session list. There is no force-close option.

```powershell
'{"session_id":"SESSION"}' | .\target\use\velto.exe manage close_session -
```
