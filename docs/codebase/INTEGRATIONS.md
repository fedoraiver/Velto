# Client connections and storage

English | [中文](INTEGRATIONS.zh.md)

[Documentation](../README.md) · [Operation reference](../guide.md) · [Architecture](ARCHITECTURE.md)

## One session, three ways in

All three clients send JSON to the engine at `ws://127.0.0.1:47351/v1` by default. Each engine serves one project. With multiple engines, choose the port of the project you want and check `get` → `result.document.file` before editing.

| Client | Connection lifetime | Where results go |
| --- | --- | --- |
| [GUI](../../ui/src/remote.rs) | A background worker keeps one WebSocket open. It obtains the English `describe` catalog and calls `sync` before publishing the first snapshot. | `Event::Snapshot` updates the display. `Event::Response` supplies command output. `Event::Preferences` updates language and catalog. |
| [CLI](../../cli/src/main.rs) | One connection per forwarded command. Pass a JSON object or `-` to read it from stdin. | Prints one JSON reply to stdout. A failed command returns a nonzero exit code. |
| [MCP](../../cli/src/mcp.rs) | The client starts `velto mcp` and exchanges one JSON-RPC message per line over stdio. Live MIDI requests share a dedicated WebSocket for the session. Other forwarded requests each open their own connection. | `tools/list` obtains the engine catalog. `tools/call` puts the serialized reply in `result.content[0].text` and reports failure with `isError`. |

The GUI Actions panel, CLI, and MCP bridge use [command](../../protocol/src/lib.rs) to insert the operation name as `op`. Supplying a second `op` inside the arguments is rejected. A direct WebSocket client includes `op` itself. The guide shows [the same seek request in each client](../guide.md).

Send a single JSON object per WebSocket text message. The [connection handler](../../engine/src/main.rs) decodes a command and waits for its reply before processing the next message. The tool catalog and diagnostics always use English.

## Choosing a read operation

| Need | Request | Interpretation |
| --- | --- | --- |
| Full view | `get` | Read the parsed project, source, diagnostics, runtime state, and settings together. |
| Base for an edit | `source` | Keep the returned `source` and `revision` together. Check `error` before editing. |
| Transport or selection | `status` | Inspect playback, selection, undo availability, and audio errors without fetching the arrangement. |
| Repeated refresh | `sync` with `since` | A matching revision gives `document: null`. Keep the cached document and still apply `status`, `settings`, `settings_file`, and `settings_error`. Omit `since` for a full snapshot. |

With no pending commands the GUI worker waits up to 33 ms during playback or 100 ms while idle before polling again. Changes to preferences update UI translations, desktop settings and the recent project list.

## Files, hardware, and trust

- The [engine](../../engine/src/main.rs) binds to IPv4 loopback, checks the `/v1` path, and rejects connections carrying an `Origin` header. There is no per-client login or read-only role. Connect trusted local clients only. Velto itself needs no model API key or database.
- The [settings store](../../engine/src/settings.rs) uses `%APPDATA%\Velto\settings.json` on Windows with a user-profile fallback. On other platforms it uses an absolute `XDG_CONFIG_HOME` or `$HOME/.config`, followed by `velto/settings.json`. `--settings` overrides the path. `get_settings` returns the actual `settings_file`. Invalid edits leave the last valid language active and populate `settings_error`.
- The [audio backend](../../engine/src/audio.rs) uses the system's default output device and sample format. If opening the device fails, editing remains available. Restore the device and call `play` again.

## Failure and recovery

The shared WebSocket client uses a one-second TCP connection timeout and eight-second read and write timeouts. The engine accepts up to 32 simultaneous connections and sets 30-second socket read and write timeouts. Live MIDI connections disable the idle read timeout so a held key needs no polling. Closing the connection releases its notes. After losing a connection the GUI waits 750 ms, drops queued requests, and reconnects with a full `sync`. A lost reply leaves the outcome uncertain. Read back the current state before repeating a write.

- [Engine responses](../../engine/src/session.rs) carry `ok`. On failure inspect `code` and `error`. A session-level error includes `revision`. Request decoding may fail earlier with `bad_request`.
- [CLI forwarding](../../cli/src/main.rs) distinguishes local argument errors (`cli`) from failures to connect, send a request, or read a reply (`transport`). The [bridge](../../cli/src/mcp.rs) handles initialization locally. Use `tools/list` to check engine access. A failed catalog lookup returns JSON-RPC error `-32603`.
- Give `tools/call` a string or integer `id`. The bridge ignores notifications without an `id`. A missing tool name or an `op` in `arguments` yields JSON-RPC error `-32602`. Once forwarded, both transport and engine failures appear in `result.content[0].text` with `result.isError` set to `true`.
