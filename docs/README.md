# Velto documentation

English | [中文](README.zh.md)

[Project home](../README.md)

Velto opens and creates only `.veltopack` projects. By default the Manager starts or reuses one engine session per package. Each [participant](collaboration.md) can select items independently or follow the desktop. Clients in a direct session share a selection.

## Start with a task

| I want to… | Start here | What to look for |
| --- | --- | --- |
| Open a project for the first time | [Quick start](../README.md) | Start the engine and GUI, change the tempo, and check the playhead. |
| Work with several projects or agents | [Collaboration](collaboration.md) | Open sessions, set track permissions and review proposals. |
| Move a project to another machine | [Project packages](project-packages.md) | Choose copied or linked media and save a `.veltopack`. |
| Find a control or understand what it changes | [Studio tour](studio.md) | Follow a clip through the arrangement, piano roll, source editor, and Actions panel. |
| Play notes with the computer keyboard | [Keyboard and layers](keyboard.md) | Switch layers, map physical keys and adjust MIDI defaults. |
| Monitor or record an input | [Audio devices](devices.md) | Select channels, arm input on a track and save a WAV take. |
| Connect a controller | [MIDI ports](midi-ports.md) | Find and connect ports, choose routes and use MIDI Learn. |
| Record notes and controls | [MIDI recording](midi-recording.md) | Arm placements and save a take from the keyboard or a connected input. |
| Export a mix or stems | [Export formats](export-formats.md) | Choose a stereo format, sample rate and file extension for the batch. |
| Reuse a curve across parameters | [Curve links](curve-links.md) · [Curve import and export](curve-io.md) | Share a source, transform individual instances and exchange shapes. |
| Preview changes to curve points | [Quantization](quantize.md) | Use the protocol to snap time and values independently and inspect collisions. |
| Move or recover a project | [Storage and recovery](codebase/INTEGRATIONS.md) · [User guide](guide.md) | Keep resources and media originals, create a template or recover a backup. |
| Try another arrangement without duplicating a track | [Track versions](track-versions.md) · [Session View and score](studio.md) | Switch the active clips or inspect the same placements in another view. |
| Recover or transform media | [Batch relink](batch-relink.md) · [Stretch and Warp](media-stretch.md) · [Separation](separation.md) | Repair missing links, change timing or import selected stems. |
| Reuse plug-in and controller setups | [Chain presets](chain-presets.md) · [Parameter macros](parameter-macros.md) · [Note expression](note-expression.md) | Review mappings and bind controls to stable targets. |
| Check a mix before export | [Physical routing](physical-routing.md) · [Level meters](level-meters.md) · [Modulation and VCA](modulation-vca.md) | Check channel assignments, held peaks and control paths. |
| Print a track or mix | [Freeze](hosted-freeze.md) · [Realtime export](realtime-export.md) · [Loudness](export-loudness.md) | Choose a processing path and check the completed job before using its file. |
| Find installed VST2, VST3 and CLAP modules | [Plugin discovery](plugin-discovery.md) | Distinguish static metadata discovery from scans that run plug-in code. |
| Find and host Audio Units on Apple silicon | [AUv2 and AUv3](audio-units.md) | Validate a registration, place a device and automate its parameters. |
| Preserve offline plugin snapshots | [Plugin history](plugin-history.md) | Follow opaque state through undo, redo and copies using simulated adapters. |
| Write a project or call an operation | [User guide](guide.md) | Look up syntax, project templates, operation arguments, and MCP setup. |
| Run a script from a shortcut or AI client | [Automation](automation.md) | Approve local scripts, inspect the selection and undo a batch. |
| Track changes across clients | [Events](events.md) | Subscribe, filter by source and recover from a truncated history. |
| Customize plugin controls | [Adapters](adapters.md) | Register a local adapter and check version and permission matching with offline examples. |
| Evaluate plugin isolation | [VST2, VST3 and CLAP hosting](plugin-host.md) | Exercise timeout and restart handling without loading a plugin. |
| Manage trusted scripts and macros | [Local packages](packages.md) | Inspect permissions and file digests, install, upgrade or disable packages. |
| Write a Node.js client | [JavaScript SDK](javascript.md) | Query selections, preview transactions and subscribe to events in a local session. |
| Measure non-audio code | [Instrumented coverage](coverage.md) · [Performance tests](performance.md) · [GUI benchmark](gui-benchmark.md) | Check coverage, compare performance and interpret simulated UI measurements. |
| Find the source for a feature | [Module map](codebase/STRUCTURE.md) | Locate the owning Rust file, key symbols, and related tools. |
| Understand how an edit reaches the speakers | [Architecture](codebase/ARCHITECTURE.md) | Trace a mute click, external saves, undo, and audio playback. |

## How the parts fit together

By default the launcher opens your copy of the [factory Sketch package](../assets/templates/Sketch.veltopack) at `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack`. [Media](../examples/Media.veltopack) contains a silent placeholder. [FL Studio](../examples/FL-Studio.veltopack) stores its three instrument parts in the package. The [Controls](../examples/adapters/controls/Controls.veltopack), [Editor](../examples/adapters/editor/Editor.veltopack) and [Offline](../examples/adapters/offline/Offline.veltopack) packages include their own state resources.

```text
velto-gui ────────────────────────┐                                   ┌── .veltopack + workspace
velto-cli ────────────────────────┤                                   ├── settings, templates, backups
Node.js SDK ──────────────────────┼── WebSocket /v1 ── velto-engine ──┼── CPAL / midir
AI host ─ stdio ─ velto-cli mcp ──┘                                   └── trusted Python worker
```

The [Cargo workspace](codebase/STACK.md) builds four programs and shared libraries for the protocol and local system services. The desktop keeps drafts locally. Closing the window does not save the package. The Node.js SDK can use `velto-manager` to find a session and WebSocket to connect. The engine checks edits proposed by approved scripts running in separate Python processes.

Changing the tempo updates the **project** in the working copy and adds an undo step. Use `save_package` to write the changes back to the package. Moving the playhead changes the **running session**. Switching languages changes the **local settings file**. Neither affects project history.

## When you are working on Velto

| Question | Reference |
| --- | --- |
| Which programs do I build, and what does each library provide? | [Stack and startup](codebase/STACK.md) |
| How do I connect a client or understand a failed request? | [Client connections and storage](codebase/INTEGRATIONS.md) |
| Where do I add an operation, grammar rule, or control? | [Changing Velto](codebase/CONVENTIONS.md) |
| Which check exercises my change? | [Testing](codebase/TESTING.md) |
| Why is a draft blocked, a clip silent, or the session out of date? | [Limits and troubleshooting](codebase/CONCERNS.md) |
| Which terms, implementation details, and decisions apply to my change? | [Domain terminology and decisions](domain.md) |
| Should I open an Issue, and what belongs in an English PR? | [Issue and PR workflow](issue-tracker.md) |
| Who acts next, and when is a change ready for review? | [Triage labels](triage-labels.md) |
| How do I keep both editions of a document current? | [Development guidelines](../AGENTS.md) |
| How do I check facts, links, translations, and review coverage? | [Documentation review](../.agents/skills/review-docs/SKILL.md) |
