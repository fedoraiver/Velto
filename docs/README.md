# Velto documentation

English | [中文](README.zh.md)

[Project home](../README.md)

Velto stores an arrangement in a single `.velto` text file. One running engine opens that file. The studio window, command line, and an AI assistant connected through MCP can all work on the same session. Once the engine accepts a clip selection from the window, other clients can read it with `status`.

## Start with a task

| I want to… | Start here | What to look for |
| --- | --- | --- |
| Open a project for the first time | [Quick start](../README.md) | Start the engine and GUI, change the tempo, and check the playhead. |
| Find a control or understand what it changes | [Studio tour](studio.md) | Follow a clip through the arrangement, piano roll, source editor, and Actions panel. |
| Play notes with the computer keyboard | [Keyboard and layers](keyboard.md) | Switch layers, map physical keys and adjust MIDI defaults. |
| Choose audio devices | [Audio devices](devices.md) | Set the buffer and channel routes, arm an input and monitor a track. |
| Connect a controller | [MIDI ports](midi-ports.md) | Approve local ports, check input events and choose output routes. |
| Export a mix or stems | [Export formats](export-formats.md) | Choose WAV or AIFF and review the bit depth and alignment of each output. |
| Preview changes to curve points | [Quantization](quantize.md) | Use the protocol to snap time and values independently and inspect collisions. |
| Find installed VST3 modules | [Plugin discovery](plugin-discovery.md) | Distinguish metadata discovery from a confirmed factory scan. |
| Preserve offline plugin snapshots | [Plugin history](plugin-history.md) | Follow opaque state through undo, redo and copies using simulated adapters. |
| Write a project or call an operation | [User guide](guide.md) | Look up syntax, project templates, operation arguments, and MCP setup. |
| Run a script from a shortcut or AI client | [Automation](automation.md) | Approve local scripts, inspect the selection and undo a batch. |
| Track changes across clients | [Events](events.md) | Subscribe, filter by source and recover from a truncated history. |
| Customize plugin controls | [Adapters](adapters.md) | Register a local adapter and check version and permission matching with offline examples. |
| Evaluate plugin isolation | [VST3 host design](plugin-host.md) | Exercise timeout and restart handling without loading a plugin. |
| Manage trusted scripts and macros | [Local packages](packages.md) | Inspect permissions and file digests, install, upgrade or disable packages. |
| Write a Node.js client | [JavaScript SDK](javascript.md) | Query selections, preview transactions and subscribe to events in a local session. |
| Measure non-audio code | [Instrumented coverage](coverage.md) · [Performance tests](performance.md) | Check test scope, read line coverage and compare performance with a baseline. |
| Find the source for a feature | [Module map](codebase/STRUCTURE.md) | Locate the owning Rust file, key symbols, and related tools. |
| Understand how an edit reaches the speakers | [Architecture](codebase/ARCHITECTURE.md) | Trace a mute click, external saves, undo, and audio playback. |

## How the parts fit together

```text
velto-ui ─────────────────────────┐                                   ┌── project.velto
velto (CLI) ──────────────────────┼── WebSocket /v1 ── velto-engine ──┼── settings.json
AI client ── stdio ── velto mcp ──┘                                   └── CPAL → audio device
```

The Cargo workspace contains four packages. `velto-protocol` supplies the data types and WebSocket client linked into the programs. `velto-engine` owns the open project, playback, selection, and history. `velto-ui` displays the current state and holds the local draft. `velto` provides both the CLI and the MCP bridge. Only the engine has to stay open for other clients to keep working.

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
