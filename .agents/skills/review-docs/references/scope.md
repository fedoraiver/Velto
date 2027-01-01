# Scope and evidence

English | [中文](scope.zh.md)

## Freeze the starting point

1. Confirm the worktree, branch, HEAD, and any base the user specified. Inspect `git status --short`, `git diff`, and `git diff --cached`. Preserve existing edits. Use [the tool](tooling.md) to capture the starting state before revising anything. A repository without a first commit uses its initial working files as the baseline.
2. Review the requested files and their references. A full review includes root documents, `docs/`, handwritten asset records, and hidden skills. Report which files received a content review, which links you checked, which files you delegated or excluded and which still need review. Counts alone cannot establish coverage.
3. Skip build output, dependency trees, temporary sessions, and test fixtures. If a fixture appears in the review inventory, follow the [manual exclusion procedure](tooling.md). The checker automatically excludes synchronization records and license files identified by its path rules. Verify provenance and links in handwritten source records without rewriting license terms.

## Choose evidence by subject

Read the [development guidelines](../../../../AGENTS.md), applicable directory instructions, [documentation index](../../../../docs/README.md), and [domain reading order](../../../../docs/domain.md). Use the current worktree to establish implementation. Keep proposals and changes from other branches separate.

- For syntax, operations, and client behavior, check the [guide](../../../../docs/guide.md) against the parser, command catalog, session, and tests. For controls, check the [studio tour](../../../../docs/studio.md) against the actual UI.
- Use the [module map](../../../../docs/codebase/STRUCTURE.md) to find the relevant code. Confirm data ownership, timing, and failure handling in the [architecture](../../../../docs/codebase/ARCHITECTURE.md) and implementation. Preserve the rationale of any relevant decisions and the causal evidence of incident reports.
- Check linked Issues and PRs for confirmed decisions and acceptance evidence when available. Follow the [issue workflow](../../../../docs/issue-tracker.md) for separate findings. Report inaccessible evidence explicitly.
