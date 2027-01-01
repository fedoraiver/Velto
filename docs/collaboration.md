# Collaborate on a managed project

English | [中文](collaboration.zh.md)

On Windows x64, the Manager finds sessions for your Windows account. One engine manages the saved package, a shared workspace and independent drafts. The [ordinary fixed-port workflow](guide.md) keeps its own access and selection rules.

Use the shared workspace to edit together and undo changes in order. To try a mix separately, choose an independent workspace. In this example A works independently on gain while B proposes a pan adjustment on the same track. A brings the approved pan into the draft before saving.

## 1. Authorize creation or choose an existing project

Configure two persistent stdio processes in your MCP host. Use the absolute path to the same build of `velto-cli.exe` for both. The [Windows launcher](../tools/Start-Velto.ps1) installs it under `target\use`. Give only A permission to create files in an existing local folder you choose.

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

Check `result.project`, `result.session_id` and `reused: false`. The Manager passes `--create` and `--claim-owner` to the new engine. You receive the Owner's persistent `result.credential` only if you request it when creating the package and that exclusive creation succeeds. Save the credential privately when it appears. If you lose the reply, use `list_sessions` to check whether the session exists. Retrying cannot retrieve the credential. Once someone claims ownership, opening the desktop cannot recover that access.

**Existing project.** Use a disposable package copy. Close any ordinary session editing that copy first. Call `open_session` with its absolute path and `desktop: true`, or find an existing session with `list_sessions`. The Manager assigns the port. In **Settings**, open **Sessions**, verify the outer package path and choose **Copy session ID**.

```json
{"name":"open_session","arguments":{"project":"C:\\Music\\Drafts\\Duo.veltopack","desktop":true}}
```

## 2. Bind both clients and open the desktop

Run `list_sessions` with `{}` in each client. Match the full path in `result.sessions` and replace `SESSION` with that row's `session_id`. Keep each bridge running. It holds one socket per bound session. Include `session_id` on every routed project call, even when only one project is open.

1. In A, call `bind_session` with `session_id`, a nonempty `actor` such as `Producer`, `"workspace":"independent"` and the private `credential` from creation. Check for `role: "owner"`. Opening a session alone does not bind A. For an existing project, use A's saved credential or omit it to join as a new Viewer and request access from a participant with project-wide `manage`.
2. In B, bind without a credential. Save the newly issued credential privately. Refresh `tools/list` after binding or changing access. Use `show_session` to open or focus the desktop.

```jsonl
{"name":"bind_session","arguments":{"session_id":"SESSION","actor":"Keys arranger","workspace":"independent"}}
{"name":"show_session","arguments":{"session_id":"SESSION"}}
{"name":"list_participants","arguments":{"session_id":"SESSION"}}
```

Check `session_id` and the canonical `project` path in each bind reply. Match both fields against the top level of the `list_participants` result and each row in `participants`. Always use the outer package path. The top-level `client_id` identifies the caller. Each row describes one live connection, including the verified desktop when connected.

| Field | How to use it |
| --- | --- |
| `actor` | Display name. Names can repeat or change on reconnect. |
| `actor_id` | Stable identity for grants and authorship. Share this ID to request access. |
| `client_id` | Identifies one connection for following. Two connections using the same credential share the actor and grants but have different client IDs. |
| `role`, `tracks`, `capabilities` | Current effective access. Check it again before editing. |
| `following`, `following_client_id` | Whether the connection follows another and, if so, its target. |

Without a credential, every bind creates a new Viewer and returns a random credential of 64 lowercase hexadecimal characters. Supplying one requires verification and restores the actor's **current** grant without returning the secret again. An invalid or revoked credential fails. Neither a display name nor either public ID proves identity.

Choose `workspace` on each bind. Owners and Editors with direct editing rights default to `"shared"`. They can request `"independent"` even when another connection with the same credential uses `"shared"`. Contributors, Reviewers and Viewers stay isolated. Contributors publish through proposals. Check the effective `workspace` in `draft_status` after binding or a grant change. Following a selection leaves the workspace unchanged.

## 3. Grant access and follow a selection

**New project claimed by A.** In A, refresh `list_participants`. Wait for `actor_id: "desktop"` to appear as a Viewer and verify B's `actor_id`. Replace `B_ACTOR_ID` below. The first call lets B work on `keys`. The second lets the desktop review proposals and save the package. A keeps sole control of grants.

```jsonl
{"name":"set_participant","arguments":{"session_id":"SESSION","actor_id":"B_ACTOR_ID","role":"contributor","tracks":["keys"]}}
{"name":"set_participant","arguments":{"session_id":"SESSION","actor_id":"desktop","role":"owner","tracks":[],"capabilities":["review","edit","save","files"]}}
```

**Existing project.** Check current grants before replacing any of them. Use actual track IDs from `get`. Ask an authorized participant to let A edit and save the gain, B contribute on `keys` and the desktop review and save. If the desktop has management rights, open **Sessions** in **Settings**. Choose **Edit access** for B, then **Contributor** and **Selected tracks**.

| Role | Default capabilities |
| --- | --- |
| `owner` | `edit`, `save`, `structure`, `propose`, `review`, `manage`, `files`, `plugins`, `devices`, `transport`, `undo` |
| `editor` | `edit`, `structure`, `propose`, `review`, `undo` |
| `contributor` | `edit`, `propose`, `undo` |
| `reviewer` | `propose`, `review` |
| `viewer` | Read access without any of the listed capabilities. |
| `revoked` | No project access. Existing connections lose access and the credential cannot bind while revoked. |

Each grant replaces the previous one for all connections of that actor. Omit `capabilities` for the defaults. An explicit list must include every capability you intend to keep. Use `[]` to remove them all. Giving B only `["propose"]` removes editing and undo. Keep B's defaults for this example.

**Saving requires a separate grant.** Owners have `save` by default. For an Editor, open **Sessions** in **Settings**, choose **Edit access** and enable **Save workspace**. You can also add `save` explicitly. To keep the default Editor capabilities too, use `"capabilities":["edit","structure","propose","review","undo","save"]`. Check `can_save` before saving. Saving writes the entire workspace, including other participants' pending edits.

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

## 4. Edit two independent drafts

In each client, read `get` and check the package path and any document error. Check that `draft_status` reports `workspace: "independent"` in both. Replace each example revision with that caller's current `result.revision`. Use `shared_snapshot` to read the last saved version without replacing the draft. For an existing project, adapt the track and starting values to the copy you opened.

In A, name the transaction and raise the gain on `keys` from −9 to −8 dB. Check that `dirty` is true and the saved version still contains −9 dB.

```jsonl
{"name":"transaction","arguments":{"session_id":"SESSION","revision":7,"name":"Raise keys by 1 dB","edits":[{"op":"set_track","track":"keys","gain":-8}]}}
{"name":"draft_status","arguments":{"session_id":"SESSION"}}
{"name":"shared_snapshot","arguments":{"session_id":"SESSION"}}
```

In B, move the pan slightly right. B still sees the original gain. Use B's latest revision to submit the draft for review.

```jsonl
{"name":"set_track","arguments":{"session_id":"SESSION","revision":7,"track":"keys","pan":0.2}}
{"name":"submit_draft","arguments":{"session_id":"SESSION","revision":8,"title":"Pan keys slightly right"}}
```

## 5. Review the proposed change

B's submission captures a fixed text diff. Further edits stay in B's draft. Private media and binary changes cannot be submitted this way. To replace a pending submission, B calls `update_draft_proposal` with the current draft `revision`, `proposal_id`, the proposal's current `version` and a `title`. To withdraw it, use `withdraw_draft_proposal` with the same identifiers and omit `title`.

In **Proposals**, check the author, project, version and diff. Accept only the pan change. An authorized reviewer using the API should read `list_proposals` first. Check `stale`, `can_accept` and `can_reject`. Replace the example ID and version with the ones reviewed, and use the reviewer's own workspace revision.

```jsonl
{"name":"list_proposals","arguments":{"session_id":"SESSION"}}
{"name":"resolve_proposal","arguments":{"session_id":"SESSION","revision":7,"proposal_id":"PROPOSAL_ID","version":1,"accept":true}}
```

A draft proposal starts at `version: 1`. Omitting `version` on `resolve_proposal` works only for that initial version. After an update, review the new diff and pass its version explicitly. Both acceptance and rejection check the version. Acceptance rechecks the saved version and both grants, then publishes only the reviewed difference. Rejection leaves the package unchanged.

## 6. Sync the approved pan and save the gain

In A, check `behind`. Compare `base_revision` with `shared_revision`, the latest saved revision. If behind, preview `sync_workspace` and inspect `diff` and `changed`. To merge the saved changes while keeping A's edits, repeat with `preview: false` at the same workspace `revision`. Stop on a conflict or an unexpected diff.

```jsonl
{"name":"draft_status","arguments":{"session_id":"SESSION"}}
{"name":"sync_workspace","arguments":{"session_id":"SESSION","revision":8,"preview":true}}
{"name":"sync_workspace","arguments":{"session_id":"SESSION","revision":8,"preview":false}}
```

Check `get` for both −8 dB and pan 0.2. Confirm `can_save` in `draft_status` and use the **updated** `revision` to save. A changed save creates a Git commit with an optional `message` and preserves undo and redo. Verify the saved document and look for the message in `commits`.

```jsonl
{"name":"save_package","arguments":{"session_id":"SESSION","revision":9,"message":"Raise keys after pan review"}}
{"name":"shared_snapshot","arguments":{"session_id":"SESSION"}}
{"name":"list_commits","arguments":{"session_id":"SESSION"}}
```

Before replacing the package, the engine checks the affected objects, current scope and original package. The whole commit fails if both actors changed the same note or if the engine cannot verify the dependencies. Your draft remains available. Compare the two versions before revising it.

## 7. Undo in a shared workspace

When two authorized editors bind to `"shared"`, they see the same draft and transaction history. If A adjusts gain and another editor then changes pan, the next project undo targets pan for either editor. Each connection keeps its own selection. Check `list_transactions` for the name, `actor_id` and `applied` state.

On a managed connection other than the verified desktop, pass the current `revision` and the exact `status.undo_id` as `transaction_id`. Read the new status before using `status.redo_id` for redo. Stop if the ID is `null` or the target changed. The numbers below illustrate one undo followed by a redo.

```jsonl
{"name":"list_transactions","arguments":{"session_id":"SESSION"}}
{"name":"get","arguments":{"session_id":"SESSION"}}
{"name":"undo","arguments":{"session_id":"SESSION","revision":14,"transaction_id":12}}
{"name":"redo","arguments":{"session_id":"SESSION","revision":15,"transaction_id":12}}
```

To reverse an earlier edit while keeping later work, preview `revert_transaction` or `revert_commit` as described in the [operation guide](guide.md). Applying the reversal adds a draft transaction. Save separately to publish it.

## 8. Keep, discard or reconnect

- **[Close the project](project-packages.md).** Apply local Source edits first. Use `keep_draft` to resume locally. A package without a saved ID can resume the shared workspace only on the unchanged original file. For `discard_draft`, set `only_mine: true` to protect other editors' work. Both operations take the current workspace `revision`.
- **Reconnect.** Use `unbind_session` with `session_id` to release one bridge connection. Other projects stay bound. After a disconnect, find the current session with `list_sessions` and verify the path. Bind with the saved credential, choose the same workspace and use the new `client_id`. Grants are local to the project path and identity. A temporary project ID cannot carry them across restarts. Check the project and history before retrying a write with an unknown outcome.
- **Close for everyone.** Close the managed desktop normally and release the remaining clients. After the last participant leaves, the engine checks for outstanding work, unsaved drafts and plug-in changes. When safe, it shuts down that project's plug-in hosts and exits immediately. A connection interruption alone does not trigger this shortcut.
- **Manage a headless session.** Sessions started without a desktop retain the idle timeout between short CLI calls. To close an idle session explicitly, call `close_session` with `session_id`. On `busy`, check `desktop`, `participants` and `active` in the session list. There is no force-close option.

## Other ways to connect

**CLI.** Use `velto-cli manage list_sessions` to inspect `result.sessions`. Each row includes `session_id`, `project`, `port`, `pid`, `build` and `desktop`. For a persistent client run `velto-cli session --manager` and send one JSON object per line. Use the tool name as `op` and put the arguments beside it. For example, after binding, send `{"op":"list_participants","session_id":"SESSION"}`.

**Local Manager.** Use `velto-cli manage open_session -` or run `velto-manager.exe --request` from the same directory. The CLI reads the arguments from stdin and adds `op`. The Manager reads one JSON line including `"op":"open_session"` from stdin and writes one JSON reply line to stdout. It starts `velto-manager.exe --serve` in the background if needed. Set `project` to an absolute `.veltopack` path and supply a Boolean `desktop`. The default `create: false` opens an existing package. Use `create: true` only for a new package. Local settings and approved media directories use absolute paths in `settings` and `media_dirs`. A different media directory list or explicitly different settings file prevents reuse. Use `show_session` to return to the running window.

**Direct WebSocket.** Connect to `ws://127.0.0.1:PORT/v1` using the verified session row. Before sending a credential, send `{"op":"describe"}` on that same socket and match both `result.session_id` and `result.project` to the row. Stop on mismatch. Send `bind_session` with the session ID. Subsequent direct engine requests omit the routing field `session_id`. The managed CLI and MCP bridge perform the `describe` check for credential binds. On Windows they also verify both endpoints of the established loopback connection and the server PID against the Manager row before every managed bind.
