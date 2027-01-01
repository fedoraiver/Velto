# Client connections and storage

English | [中文](INTEGRATIONS.zh.md)

[Documentation](../README.md) · [Operation reference](../guide.md) · [Architecture](ARCHITECTURE.md)

## Connecting to a shared session

By default the [Manager](../../manager/src/manager.rs) selects the port. Use `velto-cli manage list_sessions` to find the session ID, absolute package path and port. To open a package, send `open_session` with an absolute `.veltopack` path in `project` and a Boolean `desktop`. Add `create: true` to create a new package exclusively. An existing destination fails creation, even if the Manager could reuse its session for an ordinary open.

Only a new headless session (`create: true`, `desktop: false`) can request `claim_owner: true`. Store the returned `credential` privately. The Manager returns it once. Opening a session does not bind a participant. See [collaboration](../collaboration.md) for roles, track permissions and proposals.

Connect to `ws://127.0.0.1:PORT/v1`. For a managed session, first call `describe` on that socket and match `result.session_id` and `result.project` against the Manager row before sending a credential with `bind_session`. Omit the credential to join as a new viewer. Choose `workspace` per connection. Owners and Editors with direct editing rights default to `"shared"` and can request `"independent"`. Contributors, Reviewers and Viewers stay isolated.

Direct sessions use the selected port (default `47351`) without a Manager binding. Check `result.package.path` in the `get` response before editing.

| Client | Connection lifetime | Where results go |
| --- | --- | --- |
| [GUI](../../ui/src/remote.rs) | A background worker keeps one WebSocket open. It obtains the English `describe` catalog and calls `sync` before publishing the first snapshot. | `Event::Snapshot` updates the display. `Event::Response` supplies command output. `Event::Preferences` updates language and catalog. |
| [CLI](../../cli/src/main.rs) | `velto-cli session --manager` keeps participant connections and routes commands by `session_id`. For direct access, `velto-cli <op>` opens one socket per call and `velto-cli session` keeps one socket for newline-delimited JSON commands. | Check `ok` in each reply. A failed one-shot command exits with a nonzero code. |
| [MCP](../../cli/src/mcp.rs) | `velto-cli mcp --manager` routes JSON-RPC over stdio to managed sessions. Creation requires a local `--allow-create-in` grant. Direct `velto-cli mcp` reuses a socket after the first live MIDI, arming or recording request. | `tools/list` reports available tools. `tools/call` returns the serialized reply in `result.content[0].text` and flags failures with `isError`. |
| [Node.js SDK](../javascript.md) | Use `createManager({ managerPath })` and `openSession` to obtain a session row. `connect({ ...row, actor })` joins as a viewer over WebSocket. To reconnect independently, use `connect({ ...row, actor, credential, workspace: "independent" })`. | Read snapshots, preview and submit transactions, or poll [event subscriptions](../events.md). |

The GUI Actions panel, one-shot CLI, and MCP bridge use [command](../../protocol/src/lib.rs) to insert the operation name as `op`. Supplying a second `op` inside the arguments is rejected. A direct WebSocket client includes `op` itself. The guide shows [the same seek request in each client](../guide.md).

Send a single JSON object per WebSocket text message. The [connection handler](../../engine/src/main.rs) decodes a command and waits for its reply before processing the next message. The tool catalog and diagnostics always use English.

## Choosing a read operation

| Need | Request | Interpretation |
| --- | --- | --- |
| Workspace view | `get` | Read the working document, diagnostics and status. Direct sessions also return local settings. |
| Managed draft | `draft_status` | Check `workspace`, `can_save`, `revision`, `dirty`, `behind`, `base_revision` and `shared_revision` directly in `result`. |
| Saved document | `shared_snapshot` | Compare the last save with a managed draft without changing the workspace. Use the workspace revision for writes. |
| Base for an edit | `source` | Keep the returned `source` and `revision` together. Check `error` before editing. |
| Transport or selection | `status` | Inspect playback, selection, undo availability, and audio errors without fetching the arrangement. |
| Repeated refresh | `sync` with `since` | A matching revision gives `document: null`. Keep the cached document and update `package` and `status`. Check `draft.shared_revision` for managed participants. Direct sessions also return `settings`, `settings_file`, `settings_error`, `backup_error` and `midi_ports`. Omit `since` for a full snapshot. |

To bring a newer save into a draft, preview `sync_workspace` with the workspace `revision` and `preview: true`. Review `diff` and `changed` before repeating with `preview: false` to merge while preserving draft edits. Use the returned `revision` for subsequent requests.

With no pending commands the GUI worker waits up to 33 ms during playback or 100 ms while idle before polling again. Changes to preferences update UI translations, desktop settings and the recent project list.

## Project storage and recovery

| What to keep | What the engine stores |
| --- | --- |
| `.veltopack` | The package's [working directory](../../engine/src/package_workspace.rs) holds `project.velto` and the [resource pool](../../engine/src/resource_pool.rs) in `.velto-resources`. Keep retained pattern and curve versions, media references, opaque plug-in state and protection flags with the project. |
| [Workspace recovery](../../engine/src/session/draft_store/journal.rs) | A write-ahead log (WAL) and periodic snapshots protect unsaved edits independently of undo history. Use `keep_draft` to retain a managed draft locally. |
| [Local Git history](../../engine/src/session/version_git.rs) | A changed save records a commit. `list_commits` returns saved versions and their tags. `set_snapshot_tag` creates a new tag by commit ID. Pass `commit: null` to remove the tag. |
| Media | A direct copy embeds the media. Linked external originals must remain accessible in approved folders. The engine manages its own generated media inside the package without a CLI directory grant. Use `relink_media_link` to repair a moved original with matching contents. |
| [Templates](../../engine/src/templates.rs) | `save_template` stores a template and resources beside the settings file. `new_from_template` writes a new `.veltopack` and returns `created: true`, `revision` and its absolute path in `project`. |
| [Automatic backups](../../engine/src/session/backups.rs) | For `settings.json` keep the entire sibling `settings.backups` directory. A worker saves valid text and resources, including unused versions, then publishes metadata. Drafts, session history and trust decisions stay out of backups. |

Check `package.dirty` and use the current workspace `revision` for `save_package`. In managed sessions, direct publication requires `edit` and `save`. Owners have `save` by default. Editors need an explicit grant. Contributors publish through proposals. Check `can_save` and review everyone's pending changes in the workspace before saving. An optional `message` describes the Git commit.

To replace the workspace with a saved version, preserve pending work and preview `restore_snapshot` with the workspace `revision`, the string `commit` ID and `preview: true`. Inspect the diff before repeating with `preview: false`. To reverse only one commit, preview `revert_commit`. Applying a reversal that changes content adds a draft transaction and leaves Git history intact.

To make an independent [package](../project-packages.md), preview `pack_project`, review the media and destination, then repeat the request with the returned `preview_id`. To recover a verified backup, use `recover_backup` with a new `.veltopack` destination. It returns `revision` and `path`. These operations and `new_from_template` leave the current session on its original package. Choose unused destinations and open the new package separately with `open_session`.

Use `collect_project` only to export an [archive directory](../../engine/src/session/collect.rs). Velto cannot open the directory or its internal `project.velto` as a project. Keep backup and template materials together for their respective recovery operations. See the [guide](../guide.md) for retention and conflicts.

## Permissions and process boundaries

- The [engine](../../engine/src/main.rs) binds to IPv4 loopback, checks the `/v1` path and rejects connections carrying an `Origin` header. Direct sessions trust local clients. Client labels identify event sources. Managed sessions enforce participant permissions separately. Velto itself needs no model API key or database.
- The [settings store](../../engine/src/settings.rs) uses `%APPDATA%\Velto\settings.json` on Windows with a user-profile fallback. On other platforms it uses an absolute `XDG_CONFIG_HOME` or `$HOME/.config`, followed by `velto/settings.json`. `--settings` overrides the path. `get_settings` returns the actual `settings_file`. Invalid edits leave the last valid language active and populate `settings_error`.
- [User actions](../automation.md) come from a local `--actions` manifest. The engine checks script digests, grants and conditions. A [Python worker](../../engine/src/scripts.rs) receives a filtered snapshot and returns proposed edits or deferred requests. These checks govern the SDK. Python still runs with the user's operating-system privileges. MCP access to a user action requires `expose_to_mcp`.
- The verified desktop can connect [MIDI ports](../midi-ports.md), prepare [audio input](../devices.md) and start recording on request. Other clients still need explicit startup grants. `--allow-midi` shares a named port, `--allow-audio-input` shares monitoring and `--allow-audio-recording` shares input and recording. Projects, templates, layouts and saved preferences grant no access. These sharing switches apply only to direct sessions. Track write access alone grants no device access.
- For [MIDI recording](../midi-recording.md) keep the take on one socket. For an audio take, use the connection that directly armed the input. Saving creates a separate WAV and adds its media reference and clip in one undo step. Undo leaves the WAV in place.
- Velto discovers VST2, VST3 and CLAP modules on [Windows x64](../plugin-discovery.md) and macOS arm64. Native scans run plug-in code in a child process with the user's privileges. On Windows x64, the verified desktop can scan, start the [host](../plugin-host.md) and open supported editors without an extra Velto prompt. On macOS arm64, each request to open a CLAP or VST2 Cocoa editor requires separate approval. The worker checks module identity. [Offline adapters](../adapters.md) model state and parameter changes. When an instance reports `can_save_state: true`, **Save plug-in state** records its state in the current workspace's history. On Windows, an independent GUI or CLI needs local approval or a matching saved decision to launch a host. MCP and scripts cannot launch hosts or operate editors.

## Failure and recovery

The shared WebSocket client uses a one-second TCP connection timeout and eight-second read and write timeouts. The engine accepts up to 32 simultaneous connections and sets 30-second socket read and write timeouts. Live input and recording requests disable the socket's idle read timeout. Disconnecting releases held notes and discards open takes on that connection. After losing a connection the GUI waits 750 ms, drops queued requests, and reconnects with a full `sync`. A lost reply leaves the outcome uncertain. Read back the current state before repeating a write.

- [Engine responses](../../engine/src/session.rs) carry `ok`. On failure inspect `code` and `error`. A session-level error includes `revision`. Request decoding may fail earlier with `bad_request`.
- [CLI forwarding](../../cli/src/main.rs) distinguishes local argument errors (`cli`) from failures to connect, send a request, or read a reply (`transport`). The [bridge](../../cli/src/mcp.rs) handles initialization locally. Use `tools/list` to check engine access. A failed catalog lookup returns JSON-RPC error `-32603`.
- Give `tools/call` a string or integer `id`. The bridge ignores notifications without an `id`. A missing tool name or an `op` in `arguments` yields JSON-RPC error `-32602`. Once forwarded, both transport and engine failures appear in `result.content[0].text` with `result.isError` set to `true`.
