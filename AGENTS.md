# Developing Velto

English | [中文](AGENTS.zh.md)

## Planning and tracking

Follow the [domain reading order](docs/domain.md) to find the relevant terms, decisions, and implementation. Before changing code, dependencies, or build configuration, [search open and closed Issues](docs/issue-tracker.md). Keep closed Issues read-only. Follow the [triage label mapping](docs/triage-labels.md) when assessing work.

Write all Issue and PR titles, bodies, comments, reviews, and replies in English, including drafts. Write code comments and documentation comments in English, including in examples.

Commit each independent feature on its working branch as soon as it is complete. The main thread must regularly merge verified features into `master` without waiting for unrelated work to finish.

## Postmortems

When diagnosing a problem, you can search `docs/postmortem/` by symptom, error text or module. Check whether the evidence still applies to the current code.

You must record the lesson for future agents in `docs/postmortem/` whenever you fix a bug, correct a design, code or architecture error, or resolve a performance bottleneck. Use one bilingual record per independent problem. Add later fixes and verification for the same problem to its existing record. Link related but independent records directly using descriptive titles.

Generate one random UUID v4 in lowercase for each new record. Use the same `<uuid>-<short-description>` stem for its `.md`, `.zh.md` and `.i18n.yaml` files. Keep the UUID stable. Use a descriptive heading without the ID. Omit dates and sequence numbers from filenames. Do not maintain a shared index.

Include the trigger and symptoms, root cause, fix, verification method and results, and what remains unverified. Cite relevant source and regression checks. Label changes in user requirements separately from defects. Follow the bilingual documentation rules below.

## Development principles

1. Design the interface, data and behavior before implementing a feature. Specify inputs, outputs, errors, permissions, units and undo semantics where applicable.
2. Ship basic workflows ready to use, even when scripts could implement them. Examples include Tap Tempo, project templates, batch export and stem export. These features must work without requiring users to write scripts, install extensions or set up development tools. Use the same public interfaces for built-in features, scripts, CLI, MCP and GUI.
3. Check what users can already build with the public API. Leave nonessential creative algorithms such as arpeggiation and strumming, personal combinations and specialized workflows to users when the API suffices. Where capabilities are missing, add the smallest reusable interface and verify that users can combine the operations.
4. Give every editable object a stable ID. Distinguish the source object from each of its instances.
5. Provide a common interface to discover, read, write and automate every adjustable parameter.
6. Expose all operations suitable for automation to scripts and AI clients. Respect the user's trust decisions and enforce permissions.
7. Use the same public project operations and behavior in the built-in GUI, user extensions, CLI and MCP.
8. Let users register actions, menus, shortcuts, panels and components. Preserve the `key`, `command` and `when` fields on each binding and support multi-step chords. Never hardcode shortcuts in business logic, input dispatch, fallback paths or UI hints. Keep factory bindings in shared, configurable resources. Resolve action triggers and hints from the same effective bindings. Persist user changes and removals, including empty binding lists. Initialize defaults only for missing settings or when the user explicitly requests a reset. Never reinsert cleared bindings on startup. Provide a visual editor for custom panels. Users choose which built-in and custom panels to enable, show, hide, arrange, dock, detach or keep on top. Save and restore these choices and offer a reset to defaults. Loading a layout must never grant script permissions.
9. Keep real-time execution, data consistency and resource lifetimes under engine control. Ordinary scripts must never block the audio callback.
10. Verify extensibility with real use cases. Avoid designing specialized interfaces for hypothetical requirements.
11. Animate interface reordering, movement, docking and similar changes so users can follow each item. Honor the global interface animation setting. When animation is off, show the final position immediately. Keep hit testing, selection, cancellation and commits independent of intermediate frames. Give every Velto window and dialog a draggable title area. Keep modal windows modal while moving them.
12. Scale the axes independently in Arrangement, the piano roll, standalone curves and Steps. Keep embedded time axes aligned to their host and node canvases proportional. Provide scrollbars with a draggable center and handles that resize the view while anchoring the opposite end. Allow users to rebind or clear wheel gestures and shortcuts. Support fitting content or a selection and resetting the view. Allow zooming out beyond Fit. Keep margins outside the editable domain. Retain the view per panel and honor the animation setting. Navigation must leave the project and its undo history unchanged.
13. Prefer a single, complete interface for each feature. When a dedicated interface already provides the full workflow, avoid duplicating only part of it elsewhere. Other views can offer navigation, focus on a specific item or provide essential shortcuts. Offer another embedded or simplified interface only for a clear, distinct workflow.

## Code changes

- **Project operations** Define parameters and an English description on `Command` in [api.rs](engine/src/api.rs) with `#[schemars(description = "...")]`. Implement behavior in [session.rs](engine/src/session.rs). The GUI command palette and MCP tool list come from `describe`. New buttons must call the same backend commands so CLI and MCP clients can perform the same actions.
- **Client and engine responsibilities** Keep shared data types and the WebSocket client in [protocol/src/lib.rs](protocol/src/lib.rs). The engine owns file access, file watching, playback, and undo. The GUI, CLI, and MCP access these features through the API.
- **GUI paths** Format each filesystem path with [UiPath](ui/src/widgets/path.rs) in composite text or use `display_path` for a widget. Apply this to labels, enabled and disabled tooltips, diagnostics, messages and bubbles. Use `path_field` or `path_list_field` for editable paths. Keep the original value for untouched inputs, file operations, requests, cache keys and identity comparisons. Only `UiPath::raw()` exposes the original spelling. Preserve device and volume namespaces. Never replace prefixes across arbitrary text or JSON. Cover both the displayed text and the original request with simulated input. The [CI check](tools/check_ui_paths.py) detects direct uses of raw paths in GUI text.
- **Text projects** Use the current project format. Backward compatibility with earlier project formats is unnecessary. Remove branches that exist solely to read obsolete formats. Check grammar changes against the [guide](docs/guide.md) and [example](assets/templates/Sketch.veltopack). For API writes to a project, check `revision`, validate the proposed text, and recheck the original text on disk immediately before replacing the file. After an invalid external save, report diagnostics and retain the last valid project if one exists. Preserve comments, line endings, and untouched text during local edits.
- **Real-time audio** Prepare playback data on the control thread. Bound the work in the audio callback and avoid file I/O, network requests, heap allocation, and blocking waits.
- **Language and settings** The UI defaults to English and supports Simplified Chinese. Keep all source code, tests, diagnostics and API descriptions in English. Store Chinese UI translations in [locale resources](assets/locales/) and keep operation names, JSON fields, and project syntax stable. [settings.rs](engine/src/settings.rs) checks the settings file's own contents before writing. Preferences stay outside the project revision and shared undo history. The desktop keeps local undo steps for time snap mode and grid spacing. Interleave these steps with project edits only in that desktop session.

## File locations

The root [README](README.md) is the quick start. Keep detailed documentation in `docs/`, assets in `assets/`, executable scripts in `tools/`, and examples in `examples/`. Scripts locate the repository root from their own location and resolve user-supplied relative paths from the caller's working directory. Update both editions of the guide when public operations, project syntax, or startup instructions change.

## Bilingual documentation

Maintain every Markdown document as three sibling files. `name.md` contains English, `name.zh.md` contains Simplified Chinese, and `name.i18n.yaml` records the reviewed section hashes. You can edit either language first. Use the model's own language capabilities to translate the changed sections in context and update the other edition in the same change. Reconcile edits on both sides before recording them.

For documentation reviews, follow [review-docs](.agents/skills/review-docs/SKILL.md). Its scripts and references live with the skill. All review subagents use `gpt-6.3-astra` with reasoning effort chosen for each task's difficulty.

Place the language switcher immediately after the first H1, following the README. Link to documents in the reader's language. Match heading levels, lists, tables, link targets, and code blocks. The checker compares code blocks directly and omits them from the hashes. It cannot assess translation quality.

Use Python 3.10 or later. In PowerShell, create the virtual environment and install the documentation and GUI path check dependencies once. Activate it again in each new terminal.

```powershell
python -m venv .venv
.\.venv\Scripts\Activate.ps1
python -m pip install -r .\tools\requirements-docs.txt
python -m pip install -r .\tools\requirements-ui-paths.txt
```

Use `--list` to find changed sections. After checking both editions, run `--write` on the reviewed pairs and include their records in the change. `--write --all` confirms the entire repository. Neither form translates or edits Markdown. The [CI workflow](.github/workflows/docs.yml) checks all pairs on pushes and pull requests.

```powershell
python .\tools\doc_sync.py --list
python .\tools\doc_sync.py --write .\docs\guide.md
```

## Verification

Run the checks relevant to your change from the repository root.

```powershell
python .\tools\doc_sync.py
python -m unittest discover -s tools -p test_doc_sync.py
python -m unittest discover -s tools -p test_ui_paths.py
python .\tools\check_ui_paths.py
cargo fmt --all --check
cargo test --workspace --locked
cargo build --workspace --locked
python .\tools\e2e.py --gui
```

Build after source changes. The end-to-end tests use [debug_directory](tools/isolated_session.py) to find the debug binaries. The default is `target/debug`. Check `CARGO_TARGET_DIR` or Cargo metadata for a different output root and `CARGO_BUILD_TARGET` for a target subdirectory. A standalone `cargo test` skips `live_gui_parity`. The end-to-end test script starts a temporary engine. Add `--gui` to run `live_gui_parity` against that engine with simulated input in a headless egui context. For manual write tests, use a project copy, a separate port, and a temporary `-Settings` path to protect active projects and local preferences.
