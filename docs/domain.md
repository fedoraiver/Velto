# Domain terminology and decisions

English | [中文](domain.zh.md)

## What to read first

1. Start with the [development guidelines](../AGENTS.md). Use the [module map](codebase/STRUCTURE.md) to find the code and tests responsible for the behavior.
2. For project state, playback timing, or changes across clients, read the [architecture](codebase/ARCHITECTURE.md) and verify the sequence in the source. For a syntax or operation change, compare the [guide](guide.md) with the `project.velto` inside the [factory Sketch package](../assets/templates/Sketch.veltopack). For a control, follow the [studio tour](studio.md).
3. For goals, trade-offs, or planned behavior, read the [related Issues](issue-tracker.md) and the implementation and review in linked PRs. Distinguish what works today, what maintainers have accepted, and what remains open. A single example project cannot establish design intent.
4. If a context document covers this work, follow its terminology and decision links. Otherwise continue with the sources above.

## Distinguish the state that changes

| Term | Example | Where to check |
| --- | --- | --- |
| Project package | Only a `.veltopack` path identifies a project to open or create. `save_package` writes the working copy back to that package. | [Manager](../manager/src/manager.rs) · [Workspace](../engine/src/package_workspace.rs) |
| Project source | When `set_tempo` changes the internal `project.velto` text, the engine advances the revision and adds an undo step. | [Session](../engine/src/session.rs) |
| Session | A successful `seek` changes `status.beat` for connected clients without changing the project revision or undo history. | [Protocol](../protocol/src/lib.rs) |
| Local settings | Switching the interface language persists a preference outside the project history. | [Settings](../engine/src/settings.rs) |

If a change to the working copy fails to parse, `get` can show two versions. `document.source` contains the text the engine read and `document.error` explains the failure. `document.project` holds the last valid arrangement, or `null` if none has loaded. Repair the source using the current text and revision. Velto uses working files, archive directories and recovery data internally. You cannot open them as projects.

Use the same terms in Issues, PRs, refactoring plans, diagnostic hypotheses, and test names. Keep operation names and JSON fields exact. When a term is missing, check existing usage and flag any unresolved ambiguity for clarification. If a proposal conflicts with a confirmed decision, cite that decision and explain why the change is needed and what it affects.

## When to add context documents

- Create a root `CONTEXT.md` only when a shared vocabulary, boundary, or decision needs a durable definition. Read it and the decisions it cites. Use its preferred terms and avoid synonyms it explicitly rules out.
- If distinct contexts emerge, index their responsibilities, source paths, and individual `CONTEXT.md` files in a root `CONTEXT-MAP.md`. Read the map first, then each affected context and the relevant global decisions. Document their interactions for work that crosses boundaries.
- Update this reading order and the root guidelines together when adopting that layout. Maintain both languages and the review records for any new documents.
