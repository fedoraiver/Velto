# Collaborate on a managed project

English | [中文](collaboration.zh.md)

On Windows x64, two local MCP clients and the desktop can work in one managed session. The Manager finds sessions for your Windows account. Each project has its own engine, revision and history. The [ordinary fixed-port workflow](guide.md) keeps its own access and selection rules.

Here, client A creates a project and previews a gain change. Client B proposes a pan change on the same track. You review it on the desktop, then A commits the gain change and B checks whether the pan change can still be undone.

## 1. Authorize creation or choose an existing project

Configure two persistent stdio processes in your MCP host. Use the absolute path to the same build of `velto.exe` for both. The [Windows launcher](../tools/Start-Velto.ps1) installs it under `target\use`. Give only A permission to create files in an existing local folder you choose.

| Client | Startup arguments |
| --- | --- |
| A | `["mcp","--manager","--allow-create-in","C:\\Music\\Drafts"]` |
| B | `["mcp","--manager"]` |

You can repeat `--allow-create-in` for additional absolute directories. MCP calls cannot add roots. Use a host that can keep credentials private and exclude them from request and response logs, transcripts and broadcasts. Never put a credential in a project, display name, proposal or shared example.

The JSON lines below are `tools/call` parameters. Send one at a time. Read the Velto JSON reply in the tool's text content. Check `ok` before using `result`. On failure inspect `code` and `error`.

**New project.** In A, choose an unused absolute `.veltopack` path whose parent resolves inside the approved directory. `create: true` fails if the destination exists. For both creation and opening, MCP rejects `settings` and `media_dirs`. Use the local CLI to supply those paths.

Here A explicitly requests the Owner credential for a new headless session.

```json
{"name":"open_session","arguments":{"project":"C:\\Music\\Drafts\\Duo.veltopack","desktop":false,"create":true,"claim_owner":true}}
```

Check `result.project`, `result.session_id` and `reused: false`. Only successful exclusive creation with this explicit claim returns a one-time copy of the Owner's persistent `result.credential`. In this example the Manager passes `--create` and `--claim-owner` to the new engine. Ordinary creation, opening an existing file and reusing a session never issue an Owner credential. If the response is lost, check `list_sessions` and use the desktop to grant access. Retrying cannot recover the secret.

**Existing project.** Use a disposable package copy. Close any ordinary session editing that copy first. Call `open_session` with its absolute path and `desktop: true`, or find an existing session with `list_sessions`. The Manager assigns the port. In **Settings → Sessions**, verify the outer package path and choose **Copy session ID**.

```json
{"name":"open_session","arguments":{"project":"C:\\Music\\Drafts\\Duo.veltopack","desktop":true}}
```

## 2. Bind both clients and open the desktop

Run `list_sessions` with `{}` in each client. Match the full path in `result.sessions` and replace `SESSION` with that row's `session_id`. Keep each bridge running. It holds one socket per bound session. Include `session_id` on every routed project call, even when only one project is open.

1. In A, call `bind_session` with `session_id`, a nonempty `actor` such as `Producer` and the private `credential` from creation. Check for `role: "owner"`. Opening a session alone does not bind A. For an existing project, use A's saved credential or omit it to join as a new Viewer and ask the desktop for access.
2. In B, bind without a credential. Save the newly issued credential privately. Refresh `tools/list` after binding or changing access. Use `show_session` to open or focus the desktop.

```jsonl
{"name":"bind_session","arguments":{"session_id":"SESSION","actor":"Keys arranger"}}
{"name":"show_session","arguments":{"session_id":"SESSION"}}
{"name":"list_participants","arguments":{"session_id":"SESSION"}}
```

Check `session_id` and the canonical `project` path in each bind reply. Match both fields against the top level of the `list_participants` result and each row in `participants`. Always use the outer package path. The top-level `client_id` identifies the caller. Each row describes one live connection, including the verified desktop when connected.

| Field | How to use it |
| --- | --- |
| `actor` | Display name. Names can repeat or change on reconnect. |
| `actor_id` | Stable identity for grants, authorship and undo. Share this ID to request access. |
| `client_id` | Identifies one connection for following. Two connections using the same credential share the actor and grants but have different client IDs. |
| `role`, `tracks`, `capabilities` | Current effective access. Check it again before editing. |
| `following`, `following_client_id` | Whether the connection follows another and, if so, its target. |

Without a credential, every bind creates a new Viewer and returns a random credential of 64 lowercase hexadecimal characters. Supplying one requires verification and restores the actor's **current** grant without returning the secret again. An invalid or revoked credential fails. Neither a display name nor either public ID proves identity.

## 3. Grant access and follow a selection

In **Settings → Sessions**, refresh participants and match B's `actor_id`. Choose **Edit access → Contributor → Selected tracks**, select only `keys` and apply. On an existing project grant A the required access too. Use actual track IDs from `get` if they differ. If A has project-wide `manage` and the capabilities being granted, it can make the same change for B.

```json
{"name":"set_participant","arguments":{"session_id":"SESSION","actor_id":"B_ACTOR_ID","role":"contributor","tracks":["keys"]}}
```

| Role | Default capabilities |
| --- | --- |
| `owner` | `edit`, `structure`, `propose`, `review`, `manage`, `files`, `plugins`, `devices`, `transport`, `undo` |
| `editor` | `edit`, `structure`, `propose`, `review`, `undo` |
| `contributor` | `edit`, `propose`, `undo` |
| `reviewer` | `propose`, `review` |
| `viewer` | Read access without any of the listed capabilities. |
| `revoked` | No project access. Existing connections lose access and the credential cannot bind while revoked. |

Each grant replaces the previous one for all connections of that actor. Omit `capabilities` for the role defaults. An explicit list can only narrow them. For example, adding `"capabilities":["propose"]` to B's grant permits proposals but removes direct edits and undo. `"capabilities":[]` removes every capability. Restore the defaults for this walkthrough.

**A Contributor needs at least one explicit track ID.** For other roles, omitting `tracks` or sending `[]` gives project-wide scope. Use unique existing track IDs to limit operations. Participants can still read the rest of the project. Direct commands and edits inside batches are checked. A shared pattern change must cover every track using it. Removing the last authorized track reduces the actor to Viewer. Recreating the track does not restore the grant.

Adding a track requires project-wide scope and `structure` in addition to `edit`. Granting access requires project-wide `manage`, and you can only grant capabilities you hold. To withdraw access, call `set_participant` with the same `actor_id` and `role: "revoked"`. The desktop authenticates through a private pipe with `actor_id` set to `desktop` and starts as an Owner. You can restrict or revoke it too. Keep at least one project-wide Owner with `manage`.

Even an Owner must meet the separate local requirements for files, plug-ins, devices and transport. Directory grants for external media, approvals, device ownership and desktop-only operations still apply. Managing media generated inside the package needs no additional CLI directory grant.

Each connection starts with its own selection. In B, use A's `client_id` to follow A, or omit `client_id` to follow the verified desktop. Use the last call to stop.

```jsonl
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":true,"client_id":"A_CLIENT_ID"}}
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":true}}
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":false}}
```

Following shares the target's selection and focus for inspection. It grants no control of their windows or additional permissions and leaves the revision unchanged. Following ends when you successfully call `select`, the target disconnects or its access is revoked. Self-following and cycles are rejected.

## 4. Preview in A and review B's proposal

Both clients should call `get` and check `result.document.file` and `result.document.error`. If there is an error, wait for a repair and read again. Use the same current `result.revision` in place of `7` below. The new project's `keys` track starts at −9 dB. Gain values are absolute dB and pan runs from −1 to 1.

**A** previews a gain change and saves `result.base`. Leave the commit until after review.

```json
{"name":"merge_transaction","arguments":{"session_id":"SESSION","revision":7,"preview":true,"edits":[{"op":"set_track","track":"keys","gain":-8}]}}
```

**B** proposes moving the pan slightly right. Neither preview nor submission edits the project.

```json
{"name":"propose_transaction","arguments":{"session_id":"SESSION","revision":7,"title":"Pan keys slightly right","edits":[{"op":"set_track","track":"keys","pan":0.2}]}}
```

**On the desktop**, open **Proposals**, refresh and choose **Review proposal**. Check the author and confirm that the diff changes only the pan. Choose **Accept proposal** to continue. An authorized reviewer can also use these calls with the actual proposal ID and current revision.

```jsonl
{"name":"list_proposals","arguments":{"session_id":"SESSION"}}
{"name":"resolve_proposal","arguments":{"session_id":"SESSION","revision":7,"proposal_id":"PROPOSAL_ID","accept":true}}
```

Check `stale`, `can_accept` and `can_reject` separately in `result.proposals`. The reviewer needs `review` and scope for the edits. Acceptance rechecks the author's `propose` permission and scope, the project, revision, source, preview and diff. The engine can verify an offline author by `actor_id`. Revoking access can block acceptance even when `stale` is false.

Acceptance commits one transaction credited to B. Rejection (`accept: false`) removes a proposal without a project undo step. A saved proposal can remain visible after restart, but acceptance requires a current proposal from the live session. If stale, reject it where allowed, read the latest project and submit again.

## 5. Merge A's independent change

In A, replace `BASE` with the preview's `result.base`. Keep the **original revision** and **identical ordered edits**, even though accepting B's proposal advanced the revision.

```json
{"name":"merge_transaction","arguments":{"session_id":"SESSION","revision":7,"base":"BASE","edits":[{"op":"set_track","track":"keys","gain":-8}]}}
```

Read back the track. If only the pan changed since preview, expect −8 dB gain with pan still at 0.2. A plain `transaction` requires the current revision.

The merge `base` belongs to one actor, session and open project. Successful commit consumes it. For supported edits, the engine can distinguish individual parameters, clips, notes and curve objects by stable identity. Shared sources, linked objects, routing or timing can still connect changes. An unsupported or ambiguous batch may require its original revision. If the `base` expires or any dependency conflicts, `conflict` leaves the whole batch unapplied. Read again and make a fresh preview.

## 6. Undo B's change without losing A's work

In B, call `list_changes`. Find the pan transaction in `result.changes` by `actor` (B's stable `actor_id`), `objects` and `parameters`. Check `dependencies` for earlier related transactions and `blocked_by` for later ones. Use `can_undo` and `blocked_reason` for this caller. An empty `blocked_by` alone does not establish permission.

If eligible, use the row's `transaction_id` and the **current** `result.revision` from the list in place of `9`. Omit `actor` to target your own work.

```json
{"name":"undo_change","arguments":{"session_id":"SESSION","revision":9,"transaction_id":"PAN_TRANSACTION_ID"}}
```

Check that the pan returned to its previous value and the gain stayed at −8 dB. Selective undo adds a new edit. On the desktop, **Selective undo → Undo this change** targets the selected row. To target another author through the API, include that row's `actor`. This also requires `manage`. The engine rechecks `undo`, `edit`, current scope and any permissions needed to restore the affected objects.

Recent history can include notes, clip placements and curve points as well as mix parameters. The engine can refuse to undo the whole transaction if someone changed the pan again, an object is ambiguous or undoing would leave an invalid project. Restoring plug-in or media declarations requires the verified desktop and corresponding permissions. Older entries can expire and an external save can break the history. Review the latest project before making a correction. Global undo can reverse someone else's latest edit.

## 7. Save, reconnect and close

- **[Save the package](project-packages.md).** Commit any Source draft you want to keep. Edits update the working copy. On the authorized desktop choose **File → Save current package** and confirm before sharing or closing. Closing the window does not write back the package. Unsaved changes block session closure.
- **Reconnect.** Use `unbind_session` with `session_id` to release one bridge connection. Other projects stay bound. After a disconnect, find the current session with `list_sessions` and verify the path. Bind with the saved credential and use the new `client_id`. Grants are local to the project path and identity. A temporary project ID cannot carry them across restarts. Check the project and history before retrying a write with an unknown outcome.
- **Close for everyone.** Finish active work, close the desktop, release the clients and call `close_session` with `session_id`. On `busy` check `desktop`, `participants` and `active` in the session list. There is no force-close option.

## Other ways to connect

**CLI.** Use `velto manage list_sessions` to inspect `result.sessions`. Each row includes `session_id`, `project`, `port`, `pid`, `build` and `desktop`. For a persistent client run `velto session --manager` and send one JSON object per line. Use the tool name as `op` and put the arguments beside it. For example, after binding, send `{"op":"list_participants","session_id":"SESSION"}`.

**Local Manager.** Use `velto manage open_session` or send one JSON line to the matching `velto-engine.exe --manage`. Set `project` to an absolute `.veltopack` path and supply a Boolean `desktop`. The default `create: false` opens an existing package. Use `create: true` only for a new package. Local settings and approved media directories use absolute paths in `settings` and `media_dirs`. A different media directory list or explicitly different settings file prevents reuse. Use `show_session` to return to the running window.

**Direct WebSocket.** Connect to `ws://127.0.0.1:PORT/v1` using the verified session row. Before sending a credential, send `{"op":"describe"}` on that same socket and match both `result.session_id` and `result.project` to the row. Stop on mismatch. The managed CLI and MCP bridge perform this check for credential binds. Send `bind_session` with the session ID. Subsequent direct engine requests omit the routing field `session_id`. Before any managed bind, the Windows CLI and MCP bridge also check that both endpoints of the established loopback connection match the server process ID in the Manager row.
