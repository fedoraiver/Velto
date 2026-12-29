# Velto documentation

English | [中文](README.zh.md)

[Project home](../README.md)

Each engine owns one open project. In an ordinary session clients share the selection. In a managed session each participant starts with an independent selection and can follow the desktop. Plain `.velto` projects can reference a resource pool and external media.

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
| Export a mix or stems | [Export formats](export-formats.md) | Choose WAV or AIFF and review the bit depth and alignment of each output. |
| Reuse a curve across parameters | [Curve links](curve-links.md) · [Curve import and export](curve-io.md) | Share a source, transform individual instances and exchange shapes. |
| Preview changes to curve points | [Quantization](quantize.md) | Use the protocol to snap time and values independently and inspect collisions. |
| Move or recover a project | [Storage and recovery](codebase/INTEGRATIONS.md) · [User guide](guide.md) | Keep resources and media originals, create a template or recover a backup. |
| Find installed VST2, VST3 and CLAP modules | [Plugin discovery](plugin-discovery.md) | Distinguish static metadata discovery from scans that run plug-in code. |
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

```text
velto-ui ─────────────────────────┐                                   ┌── .velto + .velto-resources/
velto (CLI) ──────────────────────┤                                   ├── settings, templates, backups
Node.js SDK ──────────────────────┼── WebSocket /v1 ── velto-engine ──┼── CPAL / midir
AI client ── stdio ── velto mcp ──┘                                   └── trusted Python worker
```

The [Cargo workspace](codebase/STACK.md) builds three programs and a shared library, `velto-protocol`. The desktop keeps unsaved drafts locally. Closing it leaves the engine available to other clients. The Node.js SDK connects directly. The engine starts a separate Python process for a locally approved script and checks its proposed changes.

Three kinds of state explain most behavior. Saving the tempo changes the **project file**. Moving the playhead changes the **running session**. Switching languages changes the **local settings file**. Only the first action participates in project undo when made through the engine.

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
