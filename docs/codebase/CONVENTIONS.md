# Changing Velto

English | [中文](CONVENTIONS.zh.md)

[Documentation](../README.md) · [Module map](STRUCTURE.md) · [Development guidelines](../../AGENTS.md)

Before changing code, dependencies, or build configuration, [search open and closed Issues](../issue-tracker.md). Keep closed Issues read-only.

## Add a project operation

Use `set_tempo` as a small example. Its Rust variant is `SetTempo`, its arguments are `revision` and `tempo`, and its public name comes from Serde's `snake_case` conversion. Follow the same path for a new action.

1. Define the variant and typed fields on [Command](../../engine/src/api.rs). Supply both descriptions through `#[schemars(description = tr(...))]`, Chinese first. `describe` removes the `op` tag from the argument schema and uses it as the tool name. Reserve `lang` for the request language. The connection handler removes it before decoding `Command`.
2. Implement the effect in [Session::execute](../../engine/src/session.rs). For project writes, call `check` to reject stale revisions and read failures. `set_tempo` and `set_track` also require valid source. Keep `apply` and `replace` available for repairs. Pass the candidate to `save` for validation, a final comparison with disk, and replacement. Selection and transport changes belong to session state.
3. The [Actions panel](../../ui/src/editor.rs) and [MCP bridge](../../cli/src/mcp.rs) read the catalog. Adjust `template` if a required field needs a useful starting value. A dedicated button sends the same command. A new response field shared across clients belongs in the [protocol types](../../protocol/src/lib.rs) when it is part of a typed snapshot.
4. Check both languages, missing or extra arguments, successful execution, and failure without an unintended write. Update the [operation reference](../guide.md) in both languages and run the [cross-client tests](TESTING.md).

## Choose the right file for other changes

| Change | Start here | Check the effect on |
| --- | --- | --- |
| A syntax rule or a new pattern property | [format.rs](../../engine/src/format.rs) | Check diagnostic line numbers, forward references, repeats, and limits after expansion. Update both editions of the guide. Check [the example](../../examples/Sketch.velto) and update it if it illustrates the rule. |
| A narrow text edit | [edit.rs](../../engine/src/edit.rs) | Preserve comments, unrelated tracks, and line endings. Check the final text through the parser. |
| A new local preference | [settings.rs](../../engine/src/settings.rs) | Preserve unknown JSON fields and reject stale writes. Check loading, external edits, and the [settings window](../../ui/src/main.rs). Keep project undo independent. |
| A different sound or mix behavior | [audio.rs](../../engine/src/audio.rs) | Check the `Tone` values assembled by the session. Allocate and sort on the control thread. Bound callback work and keep file I/O, network requests, heap allocation, and blocking waits out of it. |
| A new timeline interaction | [arrangement.rs](../../ui/src/arrangement.rs) | Check both project-relative and clip-relative beats. Return a command to the window for submission. |

## Names, imports, and formatting

Rust modules and functions use `snake_case`, types and variants use `UpperCamelCase`, and constants use `UPPER_SNAKE_CASE`. For example, `send_audio` prepares `Tone` events and `MAX_VOICES` caps simultaneous voices. Visibility uses Rust's `pub` and `pub(crate)`. Within a crate, imports use `crate::` or `super::`. The engine aliases `velto_protocol` as `model`.

Check formatting with `cargo fmt --all --check`. The workspace has no custom rustfmt or Clippy configuration. Keep detailed docs in `docs/` and executable scripts in `tools/`. Derive the repository root from the script location and resolve user arguments relative to the caller.

## Errors and regression tests

- [Session dispatch](../../engine/src/session.rs) converts `Outcome` into JSON. Keep machine-readable codes stable and localize user-facing messages with [tr](../../engine/src/i18n.rs). The [CLI](../../cli/src/main.rs) prints JSON replies to stdout even for argument and transport errors. In MCP mode, reserve stdout for JSON-RPC. Engine startup diagnostics and MCP stdio errors go to stderr.
- Put focused Rust tests alongside the behavior in `#[cfg(test)]` modules. [MCP tests](../../cli/src/mcp.rs) can inject a forwarding closure. For behavior spanning real processes, add assertions to [e2e.py](../../tools/e2e.py).
