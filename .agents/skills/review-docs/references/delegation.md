# Review roles and delegation

English | [中文](delegation.zh.md)

The lead reviewer defines scope, assigns files, resolves conflicting evidence, and checks the complete change. Delegate factual review, editing, and independent review by default. For a small change, the lead may combine non-independent roles. Each file has one editor. Assign both languages and their synchronization record together. A check-only request has no editing assignment.

## Model and reasoning effort

Every subagent uses `gpt-6.3-astra`, including the factual reviewer, editor, translator, link reviewer, and independent reviewer. Select `reasoning_effort` for each assignment according to the work involved. The same role can require different levels on different files.

| Difficulty | Suggested effort | Example |
| --- | --- | --- |
| Routine | `low` | Verify a known path or correct a clearly identified typo. |
| Focused | `medium` | Translate and check one section with established terminology. |
| Cross-module | `high` | Trace a save conflict through the UI, session, file watcher, and tests. |
| Complex | `xhigh` | Reconcile conflicting evidence about state ownership, timing, or recovery across several documents. |

Reserve `max`, `ultra`, or `persistent` for exceptional tasks that warrant the extra work and where the runtime offers that setting. Use scripts for deterministic checks and assign only the findings that need judgment.

Before dispatch, verify the model and effort are available. Set the actual model and effort on the invocation. Start a fresh context without inherited turns and supply a self-contained brief. If the required model is unavailable, report the affected work and leave it pending. Never substitute another model or claim an invocation that did not occur.

## Assignments and handoff

- Give each agent the absolute worktree path, baseline, target files, write permissions, constraints, acceptance criteria, and deliverables. Read-only work protects controlled files, code, and external state. Explicitly name any permitted temporary report location.
- A `reviewer` identifies each issue, cites its location and evidence, and recommends a correction. The `editor` follows the [review rules](review-rules.md) and translates the affected sections directly. A `links` assignment handles ambiguous targets or anchors.
- An `independent_reviewer` must not have edited in this session. Read the full diff and compare the original and final text in both languages. Check obligations, timing and failure conditions. Return issues to the assigned editor, then recheck the affected parts independently.
- Record actual roles, model, effort, evidence, and results using [the review tool](tooling.md). Record each role separately, even when one person both reviews and edits. An `editor` assignment alone cannot support a `content_review`. The tool checks declarations. It cannot confirm that an agent was invoked or read the files.
