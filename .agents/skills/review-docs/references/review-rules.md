# Review and editing rules

English | [中文](review-rules.zh.md)

Check facts and ownership before rewriting. For every finding, give a location, the relevant rule or evidence, and a correction. Separate violations, optional wording improvements, and claims that need verification.

## What to keep

- Trace behavior, defaults, commands, file paths, and platform differences to current code, configuration, tests, or confirmed decisions. Distinguish implemented behavior, accepted design, suggestions, and open questions. If a rule conflicts with implementation, report both and preserve the rule's force.
- Review each factual clause. Keep the actor, action, conditions, sequence, obligation, exceptions, owner, side effects, failure and consequences. Before merging paragraphs, check that each distinct observation, trigger, and recovery step remains explicit. Preserve evidence and known coverage gaps. A measured result does not establish a permanent guarantee.
- Keep one complete explanation in the document that owns it. Repeat only the minimum context, behavior, failure conditions, and responsibilities needed for safe use elsewhere. A link alone can leave a critical constraint invisible.

## What to remove or move

- Remove redundant conclusions, decorative language, empty summaries, and descriptions that repeat code, configuration or tests without explaining them. Retain non-obvious constraints and reasons, the steps a reader needs, verification entry points, and observable results.
- Keep guides and references focused on current behavior. Remove review exchanges, migration history, and reasoning transcripts. Replace opaque decision numbers or audit identifiers with working links when the underlying decision matters. Preserve valid references to Issues, decisions, and outside sources.
- After a feature removal, inspect the introducing change and the purpose of affected tests, comments, and docs. Separate one-time verification from lasting regression coverage. Keep assertions that still serve an independent purpose. Report code findings with evidence and respect the editing scope.
- Search terms identify candidates. Read the full passage before changing it. A sequence can describe required handoff timing. A negative statement may document a prohibition, counterexample, or recovery constraint.

## Translation and navigation

Use the model's language capabilities to translate each changed section in context. Work from whichever language changed. Reconcile independent edits on both sides, retain unaffected wording, and compare claims sentence by sentence. Keep identifiers, commands, code blocks, numeric limits, and obligation strength intact. Treat `must`, `may`, and `must not` distinctly. Use [Velto terminology](../../../../docs/domain.md). Do not generate prose with replacement tables or feed documents to a separate translation service.

Place prerequisites before steps. Make success, common failures, and recovery easy to find. Organize references by topic. Read a link's destination before removing an explanation. After moves or splits, check inbound links and anchors in both languages and confirm the target still answers the reader's question.

Fix supported issues within the authorized scope. For a check-only request, report findings without changing documents or synchronization records. Report unsupported claims, ambiguity, and proposed changes to existing commitments separately. Do not invent conclusions, tasks, or new project constraints.
