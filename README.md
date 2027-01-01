# Velto

English | [中文](README.zh.md)

[Documentation](docs/README.md) · [Studio tour](docs/studio.md) · [User guide](docs/guide.md) · [Automation](docs/automation.md) · [Module map](docs/codebase/STRUCTURE.md)

Velto is a prototype digital audio workstation written in Rust. Open a `.veltopack` project to edit its arrangement in the Source panel or in the egui workspace, where you can dock and detach panels. The desktop, CLI and AI assistants using MCP can join the same [engine session](docs/codebase/ARCHITECTURE.md).

To share a project and its media as one file, open **File**, choose **Save a copy…**, then select **Direct copy**. A [project package](docs/project-packages.md) can also link to external originals on the same computer.

## Try Velto on Windows

If Velto is already deployed, double-click `target/use/velto-gui.exe` in File Explorer. The start page opens without a terminal window. Choose **New project**, **Open project** or an entry under **Recent projects**. Once you choose a package, the desktop starts or reuses `velto-manager.exe` in the background. The Manager starts or reuses a `velto-engine.exe` session for that project and opens the editor. If startup fails, the start page shows the error so you can retry or choose another project.

Run `velto-gui.exe --port N` to connect directly to a running engine on port `N`. Double-clicking an associated `.veltopack` opens that package directly.

Install a recent stable version of Rust and Cargo for the first build. Open Windows PowerShell 5.1 or PowerShell 7 at the repository root and run the launcher.

```powershell
.\tools\Start-Velto.ps1
```

Without `-Project`, the launcher opens Glass Tide at `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack`. On first use it verifies the [factory package](assets/templates/Sketch.veltopack) and creates your editable copy there. Later launches reuse that copy.

By default the launcher opens a [managed session](docs/collaboration.md) and returns when the Manager responds. Owners and Editors with direct editing rights share pending edits by default. Undo follows workspace order. Your next undo may reverse someone else's edit. A dot beside the window buttons marks unapplied Source edits or unsaved workspace changes.

- Review everyone's pending edits before choosing **Save** in the **File** menu. Saving writes the whole workspace to the `.veltopack` and records a Git commit when there are changes. Owners can save by default. Editors need an explicit save grant.
- To request review, open **Collaboration** in **Settings**. Under **My draft**, enter a proposal title and choose **Submit for review**. Acceptance publishes the reviewed changes. Contributors use this route.
- When closing, choose **Apply to my draft** first if you have local Source edits. Choose **Commit to project** to publish or **Keep my draft** to resume locally. Keeping a draft requires a persistent project ID. Reopen the same package on this computer with the same authorized identity and workspace. [History limits](docs/studio.md) determine how much undo and redo history Velto keeps.

If offered **Restore to my draft**, review the recovered changes before saving a copy. An earlier shared workspace may contain other people's edits. If Velto cannot verify the original package version, use **Save a copy…** in the **File** menu to save the isolated draft as a new package.

If the package is missing but its `.workspace` directory remains, the launcher stops so you can [recover your work](docs/project-packages.md). Use `-Project` to open a specific path and skip Sketch setup, including when you want to keep using an earlier repository copy. The launcher leaves that copy and its recovery directory in place.

By default, the launcher builds the workspace incrementally in `target/debug`. It checks that the GUI, CLI, Manager and engine match, then deploys them to `target/use` and runs Velto from there. On later launches, add `-UseExisting` to verify and reuse that copy without Cargo or the VST3 SDK.

The deployed desktop tries to register `.veltopack` for your Windows account. You can [check or turn off the association](docs/project-packages.md) under **Project packages** in **Settings**.

Use **Sessions** in **Settings** to share the project. Each connection chooses a workspace when it binds and starts with its own selection. Owners and Editors with direct editing rights can also choose an independent workspace. Contributors, Reviewers and Viewers stay isolated. A matching display name grants no access. After participants save, keep or discard pending changes and disconnect, close the session through **Sessions** or `close_session`.

Passing `-Port` starts an ordinary fixed-port session. All clients share the same single-user workspace, selection and history.

### Open an example or create a project

Try `.\tools\Start-Velto.ps1 -Project .\examples\FL-Studio.veltopack` to explore [three tracks sharing one instrument](docs/fl-studio.md). [Media](examples/Media.veltopack) contains a silent placeholder. [Controls](examples/adapters/controls/Controls.veltopack), [Editor](examples/adapters/editor/Editor.veltopack) and [Offline](examples/adapters/offline/Offline.veltopack) each sit beside their adapter manifest.

After running the launcher, use the matching CLI to create a new package and open its desktop. The Manager assigns the port. `create: true` requires an unused absolute path and fails if the file already exists.

```powershell
$project = Join-Path $env:TEMP "Duo-$([guid]::NewGuid()).veltopack"
@{ project = $project; desktop = $true; create = $true } |
    ConvertTo-Json -Compress | .\target\use\velto-cli.exe manage open_session -
.\target\use\velto-cli.exe manage list_sessions
```

To reopen the package, run `.\tools\Start-Velto.ps1 -Project $project` in the same terminal. See [collaboration](docs/collaboration.md) to bind a client to the session.

The interface defaults to English. Open **General** in **Settings** and set **Language** to Simplified Chinese. Without `-Settings`, Velto stores the preference in `%APPDATA%\Velto\settings.json` by default.

Only `.veltopack` files open as projects. The `project.velto` text inside a package or an exported archive directory is internal. To create another openable copy, use `pack_project`. Back up linked originals separately. See [project storage and recovery](docs/codebase/INTEGRATIONS.md).

## What you can edit

Arrange notes in the piano roll or step sequencer, link [automation curves](docs/curve-links.md), [record MIDI](docs/midi-recording.md), and export [WAV or AIFF stems](docs/export-formats.md). On the desktop opened by the launcher, choose [MIDI ports](docs/midi-ports.md) or arm an [audio input for recording](docs/devices.md) in Settings. No startup flags are necessary.

You can trim and split media clips and edit fades, pitch, stretch and Warp anchors without changing the originals. These settings persist in the project. For basic playback or export, [prepare the source](docs/guide.md) first. You need no CLI directory grant for media Velto creates inside the package. You still need permission to use external originals. Preview skips unsupported processing and reports the affected clip. Export rejects affected jobs. Velto can discover VST2, VST3 and CLAP modules on Windows x64 and macOS arm64. See the [Windows discovery guide](docs/plugin-discovery.md) for scan settings. Velto also supports [offline plug-in state](docs/plugin-history.md). The optional [VST3 host](docs/plugin-host.md) needs a matching bridge. On Windows x64, the desktop that the engine starts trusts local plug-ins by default. An independent GUI or CLI needs local approval or a matching saved decision. On macOS arm64, you must approve each request to open a native CLAP or VST2 editor. Compatibility depends on the plug-in.

## Development and testing

```powershell
cargo build --workspace --locked
cargo test --workspace --locked
python .\tools\e2e.py --gui
```

The end-to-end tests require Python 3.10 or later. They check the GUI, CLI and MCP with a temporary project and simulated egui input. The command above includes offline WAV export. See [Testing](docs/codebase/TESTING.md) for the scope of `--no-audio`.

| Directory | Contents |
| --- | --- |
| [engine](engine/) | Project files, resources, commands, history, audio graph, devices and exports |
| [protocol](protocol/) | Shared data types, timing, routing, curves and WebSocket client |
| [ui](ui/) | Native eframe windows, egui editors and custom panels |
| [cli](cli/) | Command-line client, persistent sessions and MCP stdio bridge |
| [docs](docs/README.md) | Studio controls, project syntax, architecture, and module reference |
| [assets](assets/) | Icons, wordmarks, translations and factory key bindings |
| [tools](tools/) | Launcher, Python and JavaScript SDKs, and verification scripts |
| [examples](examples/) | Example projects |

See [Stack and startup](docs/codebase/STACK.md) for dependencies and the [development guidelines](AGENTS.md) for the bilingual documentation workflow. After installing the documentation dependencies, run `python .\tools\doc_sync.py` to check all pairs.
