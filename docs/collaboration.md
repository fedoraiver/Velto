# Collaborate on a managed project

English | [中文](collaboration.zh.md)

On Windows x64, the Manager finds sessions for your Windows account. One engine manages the published package and a private draft for each authenticated actor. The [ordinary fixed-port workflow](guide.md) keeps its own access and selection rules.

In this example A changes the gain and B adjusts the pan on the same track. The desktop reviews B’s proposal. A then commits the gain while preserving the approved pan.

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

Check `result.project`, `result.session_id` and `reused: false`. Only an explicit claim on successful exclusive creation returns the Owner's persistent `result.credential`. The Manager passes `--create` and `--claim-owner` to the new engine. Save the credential privately when it appears. If the reply is lost, `list_sessions` can confirm whether the session exists. Retrying cannot retrieve the credential. If ownership was claimed, opening the desktop cannot recover that access.

**Existing project.** Use a disposable package copy. Close any ordinary session editing that copy first. Call `open_session` with its absolute path and `desktop: true`, or find an existing session with `list_sessions`. The Manager assigns the port. In **Settings → Sessions**, verify the outer package path and choose **Copy session ID**.

```json
{"name":"open_session","arguments":{"project":"C:\\Music\\Drafts\\Duo.veltopack","desktop":true}}
```

## 2. Bind both clients and open the desktop

Run `list_sessions` with `{}` in each client. Match the full path in `result.sessions` and replace `SESSION` with that row's `session_id`. Keep each bridge running. It holds one socket per bound session. Include `session_id` on every routed project call, even when only one project is open.

1. In A, call `bind_session` with `session_id`, a nonempty `actor` such as `Producer` and the private `credential` from creation. Check for `role: "owner"`. Opening a session alone does not bind A. For an existing project, use A's saved credential or omit it to join as a new Viewer and request access from a participant with project-wide `manage`.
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

**New project claimed by A.** In A, refresh `list_participants`. Wait for `actor_id: "desktop"` to appear as a Viewer and verify B's `actor_id`. Replace `B_ACTOR_ID` below. The first call lets B work on `keys`. The second gives the desktop only the project-wide capabilities needed to review proposals and save the package. A keeps sole control of grants.

```jsonl
{"name":"set_participant","arguments":{"session_id":"SESSION","actor_id":"B_ACTOR_ID","role":"contributor","tracks":["keys"]}}
{"name":"set_participant","arguments":{"session_id":"SESSION","actor_id":"desktop","role":"owner","tracks":[],"capabilities":["review","edit","files"]}}
```

**Existing project.** Check current grants before replacing any of them. Use actual track IDs from `get`. Ask an authorized participant to give A access to edit the gain, B access to contribute on `keys` and the desktop access to review and save. A desktop with the necessary management rights can grant B access under **Settings → Sessions → Edit access → Contributor → Selected tracks**.

| Role | Default capabilities |
| --- | --- |
| `owner` | `edit`, `structure`, `propose`, `review`, `manage`, `files`, `plugins`, `devices`, `transport`, `undo` |
| `editor` | `edit`, `structure`, `propose`, `review`, `undo` |
| `contributor` | `edit`, `propose`, `undo` |
| `reviewer` | `propose`, `review` |
| `viewer` | Read access without any of the listed capabilities. |
| `revoked` | No project access. Existing connections lose access and the credential cannot bind while revoked. |

Each grant replaces the previous one for all connections of that actor. Omit `capabilities` for the role defaults. An explicit list can only narrow them. For example, adding `"capabilities":["propose"]` to B's grant permits proposals but removes direct edits and undo. `"capabilities":[]` removes every capability. Only use the desktop's explicit list above for the new project claimed by A. Keep B's Contributor defaults. On an existing project, preserve any grants needed for review, saving and management.

**A Contributor needs at least one explicit track ID.** For other roles, omitting `tracks` or sending `[]` gives project-wide scope. Use unique existing track IDs to limit operations. Participants can still read the rest of the project. Direct commands and edits inside batches are checked. A shared pattern change must cover every track using it. Removing the last authorized track reduces the actor to Viewer. Recreating the track does not restore the grant.

Adding a track requires project-wide `edit` and `structure`. Granting access requires project-wide `manage`, and you can only grant capabilities you hold. To withdraw access, call `set_participant` with the same `actor_id` and `role: "revoked"`. Keep at least one project-wide Owner with `manage`.

The desktop authenticates through a private pipe as `desktop`. On its first connection, it joins as a Viewer if a project-wide Owner with `manage` already exists, even when that Owner is offline. Otherwise it starts as an Owner. On reconnect it retains its stored grant, including any restrictions or revocation.

Even an Owner must meet the separate local requirements for files, plug-ins, devices and transport. Directory grants for external media, approvals, device ownership and desktop-only operations still apply. Managing media generated inside the package needs no additional CLI directory grant.

Each connection starts with its own selection. In B, use A's `client_id` to follow A, or omit `client_id` to follow the verified desktop. Use the last call to stop.

```jsonl
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":true,"client_id":"A_CLIENT_ID"}}
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":true}}
{"name":"follow_selection","arguments":{"session_id":"SESSION","follow":false}}
```

Following another actor shows only track and clip selections that exist in the published project. Connections of the same actor can also share view details. Following grants no control over the other connection. A successful `select`, disconnection or revocation ends the corresponding follow. Self-following and cycles are rejected.

## 4. Edit two private drafts

In each client, read `get` and check the package path and any document error. Replace each example revision with that caller’s current `result.revision`. Connections with the same credential share edits and private history. Each has its own selection. `shared_snapshot` reads the published document without replacing your draft.

In A, raise the gain on `keys` from −9 to −8 dB. Check that the package still contains −9 dB.

```jsonl
{"name":"set_track","arguments":{"session_id":"SESSION","revision":7,"track":"keys","gain":-8}}
{"name":"draft_status","arguments":{"session_id":"SESSION"}}
{"name":"shared_snapshot","arguments":{"session_id":"SESSION"}}
```

In B, move the pan slightly right. B still sees the original gain. Use B’s latest revision to submit the draft for review.

```jsonl
{"name":"set_track","arguments":{"session_id":"SESSION","revision":7,"track":"keys","pan":0.2}}
{"name":"submit_draft","arguments":{"session_id":"SESSION","revision":8,"title":"Pan keys slightly right"}}
```

## 5. Review the proposed change

A Contributor submits a proposal for publication. In **Proposals**, check the author, project and diff. Accept only the pan change. An authorized reviewer can also call the following operations using the reviewer's current revision and the actual proposal ID.

```jsonl
{"name":"list_proposals","arguments":{"session_id":"SESSION"}}
{"name":"resolve_proposal","arguments":{"session_id":"SESSION","revision":7,"proposal_id":"PROPOSAL_ID","accept":true}}
```

A draft proposal freezes the reviewed text difference. Acceptance checks the shared version and both grants again, then publishes that difference. Later private edits stay private. Rejection leaves the package unchanged. Review `can_accept`, `can_reject` and `stale` before deciding. Private media and binary changes cannot be submitted as a text difference.

## 6. Commit the independent gain change

In A, compare `base_revision` and `shared_revision` in `draft_status`. Use the personal `revision` to commit. Read back the shared version and check for both −8 dB and pan 0.2.

```jsonl
{"name":"draft_status","arguments":{"session_id":"SESSION"}}
{"name":"save_package","arguments":{"session_id":"SESSION","revision":8}}
{"name":"shared_snapshot","arguments":{"session_id":"SESSION"}}
```

The engine checks the affected objects, current scope and original package before replacing it. If both actors changed the same note, or the dependencies cannot be verified, the whole commit fails. Compare the two versions before revising your draft. A failed commit retains it.

## 7. Keep, discard or reconnect

- **[Close the project](project-packages.md).** Apply local Source edits first. Choose commit, keep, discard or cancel. With a persistent project ID, `keep_draft` retains your draft locally for the same package and identity. `discard_draft` drops your own draft across its connections. Both take your current `revision`. Ordinary undo and redo operate on your own draft and never publish a reversal.
- **Reconnect.** Use `unbind_session` with `session_id` to release one bridge connection. Other projects stay bound. After a disconnect, find the current session with `list_sessions` and verify the path. Bind with the saved credential and use the new `client_id`. Grants are local to the project path and identity. A temporary project ID cannot carry them across restarts. Check the project and history before retrying a write with an unknown outcome.
- **Close for everyone.** Finish active work, close the desktop, release the clients and call `close_session` with `session_id`. On `busy` check `desktop`, `participants` and `active` in the session list. There is no force-close option.

## Other ways to connect

**CLI.** Use `velto manage list_sessions` to inspect `result.sessions`. Each row includes `session_id`, `project`, `port`, `pid`, `build` and `desktop`. For a persistent client run `velto session --manager` and send one JSON object per line. Use the tool name as `op` and put the arguments beside it. For example, after binding, send `{"op":"list_participants","session_id":"SESSION"}`.

**Local Manager.** Use `velto manage open_session` or send one JSON line to the matching `velto-engine.exe --manage`. Set `project` to an absolute `.veltopack` path and supply a Boolean `desktop`. The default `create: false` opens an existing package. Use `create: true` only for a new package. Local settings and approved media directories use absolute paths in `settings` and `media_dirs`. A different media directory list or explicitly different settings file prevents reuse. Use `show_session` to return to the running window.

**Direct WebSocket.** Connect to `ws://127.0.0.1:PORT/v1` using the verified session row. Before sending a credential, send `{"op":"describe"}` on that same socket and match both `result.session_id` and `result.project` to the row. Stop on mismatch. Send `bind_session` with the session ID. Subsequent direct engine requests omit the routing field `session_id`. The managed CLI and MCP bridge perform the `describe` check for credential binds. On Windows they also verify both endpoints of the established loopback connection and the server PID against the Manager row before every managed bind.
