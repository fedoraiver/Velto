# Client connections and storage

English | [中文](INTEGRATIONS.zh.md)

[Documentation](../README.md) · [Operation reference](../guide.md) · [Architecture](ARCHITECTURE.md)

## Connecting to a shared session

Local clients send JSON to the engine at `ws://127.0.0.1:47351/v1` by default. Each engine serves one project. With multiple engines, choose the port of the project you want and check `get` → `result.document.file` before editing.

| Client | Connection lifetime | Where results go |
| --- | --- | --- |
| [GUI](../../ui/src/remote.rs) | A background worker keeps one WebSocket open. It obtains the English `describe` catalog and calls `sync` before publishing the first snapshot. | `Event::Snapshot` updates the display. `Event::Response` supplies command output. `Event::Preferences` updates language and catalog. |
| [CLI](../../cli/src/main.rs) | `velto <op>` opens one connection per call. `velto session` keeps one socket and reads a complete JSON command including `op` per line until EOF. | Both print one reply per request. A failed one-shot command exits with a nonzero code. In session mode check each reply's `ok`. |
| [MCP](../../cli/src/mcp.rs) | `velto mcp` reads line-delimited JSON-RPC over stdio. It opens individual sockets until the first live MIDI, arming or recording request, then reuses that socket for subsequent calls. | `tools/list` combines the engine's `describe` catalog and exposed extensions. `tools/call` returns the serialized reply in `result.content[0].text` and flags failures with `isError`. |
| [Node.js SDK](../javascript.md) | A separate Node.js process connects directly over WebSocket. | Read snapshots, preview and submit transactions, or poll [event subscriptions](../events.md). |

The GUI Actions panel, one-shot CLI, and MCP bridge use [command](../../protocol/src/lib.rs) to insert the operation name as `op`. Supplying a second `op` inside the arguments is rejected. A direct WebSocket client includes `op` itself. The guide shows [the same seek request in each client](../guide.md).

Send a single JSON object per WebSocket text message. The [connection handler](../../engine/src/main.rs) decodes a command and waits for its reply before processing the next message. The tool catalog and diagnostics always use English.

## Choosing a read operation

| Need | Request | Interpretation |
| --- | --- | --- |
| Full view | `get` | Read the parsed project, source, diagnostics, runtime state, and settings together. |
| Base for an edit | `source` | Keep the returned `source` and `revision` together. Check `error` before editing. |
| Transport or selection | `status` | Inspect playback, selection, undo availability, and audio errors without fetching the arrangement. |
| Repeated refresh | `sync` with `since` | A matching revision gives `document: null`. Keep the cached document and still apply `status`, `settings`, `settings_file`, `settings_error`, `backup_error` and `midi_ports`. Omit `since` for a full snapshot. |

With no pending commands the GUI worker waits up to 33 ms during playback or 100 ms while idle before polling again. Changes to preferences update UI translations, desktop settings and the recent project list.

## Project storage and recovery

| What to keep | What the engine stores |
| --- | --- |
| `.velto` and the adjacent `.velto-resources` directory | The text selects the current definitions and placements. The [resource pool](../../engine/src/resource_pool.rs) retains pattern and curve versions, media references, opaque plug-in state and protection flags. Within a directory the manifest follows the saved project ID, or the filename until the ID is saved. |
| Original media, including recorded WAVs | The project stores paths and source bounds. Copies, templates and backups preserve references. When relocating a project, check relative paths with `check_media` and use `edit_media` to relink missing originals. |
| [Templates](../../engine/src/templates.rs) | `save_template` writes `templates/project-<id>.velto-template` beside the settings file and copies resources. `new_from_template` creates a new project ID and switches all clients to that file. |
| [Automatic backups](../../engine/src/session/backups.rs) | For `settings.json` keep the entire sibling `settings.backups` directory. A worker saves valid text and resources, including unused versions, then publishes metadata. Drafts, session history and trust decisions stay out of backups. |

Use `save_copy` for an independent project or `recover_backup` to restore a verified snapshot. Both keep references to external originals. Use `collect_project` to include approved originals and retained media versions in a movable folder. Its [portable index](../../engine/src/resource_pool/collect.rs) keeps relative paths for reuse and anchors them for ordinary copies and backups. All three operations assign a fresh project ID and leave the session open on the current file. The [guide](../guide.md) covers retention, conflicts and recovery.

## Permissions and process boundaries

- The [engine](../../engine/src/main.rs) binds to IPv4 loopback, checks the `/v1` path, and rejects connections carrying an `Origin` header. Client labels describe the source of an event. There is no per-client login or read-only role. Connect trusted local clients only. Velto itself needs no model API key or database.
- The [settings store](../../engine/src/settings.rs) uses `%APPDATA%\Velto\settings.json` on Windows with a user-profile fallback. On other platforms it uses an absolute `XDG_CONFIG_HOME` or `$HOME/.config`, followed by `velto/settings.json`. `--settings` overrides the path. `get_settings` returns the actual `settings_file`. Invalid edits leave the last valid language active and populate `settings_error`.
- [User actions](../automation.md) come from a local `--actions` manifest. The engine checks script digests, grants and conditions. A [Python worker](../../engine/src/scripts.rs) receives a filtered snapshot and returns proposed edits or deferred requests. These checks govern the SDK. Python still runs with the user's operating-system privileges. MCP access to a user action requires `expose_to_mcp`.
- The verified desktop can connect [MIDI ports](../midi-ports.md), prepare [audio input](../devices.md) and start recording on request. Other clients still need explicit startup grants. `--allow-midi` shares a named port, `--allow-audio-input` shares monitoring and `--allow-audio-recording` shares input and recording. Projects, templates, layouts and saved preferences grant no access. These sharing switches apply only to ordinary sessions. Managed participants have no device access, even with track write permission. For audio recording from a package, first collect a direct folder copy and open it.
- For [MIDI recording](../midi-recording.md) keep the take on one socket. For an audio take, use the connection that directly armed the input. Saving creates a separate WAV and adds its media reference and clip in one undo step. Undo leaves the WAV in place.
- Windows x64 supports [VST2, VST3 and CLAP discovery](../plugin-discovery.md). Native scans run native code in a child process with the user's privileges. Direct actions in the verified desktop can scan, start the [host](../plugin-host.md) and open supported editors without an extra Velto prompt. Other clients retain their existing restrictions. The worker checks module identity. [Offline adapters](../adapters.md) model state and parameter changes. When an instance reports `can_save_state: true`, **Save plug-in state** commits its state to the shared history. An independent GUI or CLI still needs local approval. MCP and scripts cannot launch hosts or operate editors.

## Failure and recovery

The shared WebSocket client uses a one-second TCP connection timeout and eight-second read and write timeouts. The engine accepts up to 32 simultaneous connections and sets 30-second socket read and write timeouts. Live input and recording requests disable the socket's idle read timeout. Disconnecting releases held notes and discards open takes on that connection. After losing a connection the GUI waits 750 ms, drops queued requests, and reconnects with a full `sync`. A lost reply leaves the outcome uncertain. Read back the current state before repeating a write.

- [Engine responses](../../engine/src/session.rs) carry `ok`. On failure inspect `code` and `error`. A session-level error includes `revision`. Request decoding may fail earlier with `bad_request`.
- [CLI forwarding](../../cli/src/main.rs) distinguishes local argument errors (`cli`) from failures to connect, send a request, or read a reply (`transport`). The [bridge](../../cli/src/mcp.rs) handles initialization locally. Use `tools/list` to check engine access. A failed catalog lookup returns JSON-RPC error `-32603`.
- Give `tools/call` a string or integer `id`. The bridge ignores notifications without an `id`. A missing tool name or an `op` in `arguments` yields JSON-RPC error `-32602`. Once forwarded, both transport and engine failures appear in `result.content[0].text` with `result.isError` set to `true`.
