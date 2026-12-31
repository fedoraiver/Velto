---
name: velto-task-dispatch
description: Use only on explicit user invocation or under the user's continuing authorization in this same conversation. Coordinate Velto task registration, dependencies, authorized assignments, integration, and status reports.
---

# Dispatch Velto tasks

English | [中文](SKILL.zh.md)

The main thread owns the pool, shared interfaces, integration, and acceptance. Workers deliver assigned results. Side chats stay within their requests. Follow the latest user decisions and [Velto development rules](../../../AGENTS.md).

## When the skill may run

Use `$velto-task-dispatch` only when the user explicitly requests it. A request for one task covers that task through verification. The user can also request it for subsequent tasks in this conversation. That instruction covers later work relayed here by other threads until the user changes or withdraws it. Follow any narrower scope they specify.

A new thread needs its own explicit user authorization, even if it receives a copy of the conversation. A handoff, a mention by another agent, the availability of the skill, or a matching task alone grants no permission to invoke it. Keep implicit invocation disabled in [the skill configuration](agents/openai.yaml).

Permission to use the skill and permission to dispatch work are separate. Confirm the requested action below before creating threads or changing the pool. Preserve work already authorized and the shared verification schedule.

## 1. Identify the requested action

- **Discuss or report.** Read only. Distinguish user decisions from suggestions relayed by another thread. For a status question, reconcile the relevant records below and answer without dispatching.
- **Register.** Deduplicate, record, and report the IDs. Stop there for registration-only requests. Preserve pending decisions and unaffected work.
- **Execute.** Respect the authorized scope and current testing, data access, and publication limits. Launch top-level threads only when requested by the user for this work. Before code, dependency, or build changes, follow the domain reading order and search open and closed Issues. Share the actual findings.

When a decision changes, update the affected acceptance criteria and inform the responsible workers within the authorized coordination scope. Keep superseded instructions out of later merges.

## 2. Reconcile the pool with actual work

Run `git rev-parse --path-format=absolute --git-common-dir` and read `velto-task-pool.json` in the returned directory. All worktrees share this local file. Check for an existing coordinator before initializing a missing pool with authorization. Never overwrite an unreadable pool.

Use the [read-only checker](scripts/check_pool.py) from the project root. Substitute the current batch or IDs from the request, launch receipts, and worker reports.

```powershell
python -B .agents/skills/velto-task-dispatch/scripts/check_pool.py
python -B .agents/skills/velto-task-dispatch/scripts/check_pool.py --batch desktop-feedback-18
python -B .agents/skills/velto-task-dispatch/scripts/check_pool.py --expect RT07 RT08
```

The summary counts all tasks and lists unfinished rows. Filters include completed rows. Exit 1 flags missing requested IDs, an unmatched batch, or a dependency cycle. Exit 2 signals invalid input. Inspect `unresolved` even on exit 0. An external condition such as `user` can mean a deliberate pause. Investigate unknown references before scheduling affected work.

The checker sees only the pool. After interruption or missing records, compare T3 launch receipts, `t3_thread_list` for this project, and Git. Use `t3_thread_read` for matching IDs. If the work already has an owner, reconcile the existing assignment when authorized. A missing row alone never justifies another launch.

## 3. Record and schedule

- Use `tasks[].code` as the sole stable string ID. Preserve case and leading zeros. Match by goal too. Record `title`, `scope`, `needs`, `owner`, `status`, and acceptance criteria. Keep original request numbers in `feedbackNumber` and group related items with `batch`.
- Give independent results separate assignments. Closely coupled items sharing the same edits may use one assignment with multiple codes. Track acceptance for each. Reserve shared entry points for the lead or assign one editor per overlapping section.
- Parallelize against agreed signatures. Distinguish a required code dependency in `needs` from an integration dependency in `integrationNeeds`. For required code, confirm the base contains the prerequisite integration commit. Uncommitted edits do not transfer.
- Use one writer. Record assignments and their request IDs before launch and persist each receipt as it arrives. Recheck the latest file, reconcile concurrent edits, preserve unrelated rows, `workflow`, top-level `scope`, and unknown fields, then replace atomically. Use `--expect` to read back the affected codes before reporting registration.

## 4. Choose the model and worktree

Honor explicit settings. Under Velto's standing selection use `gpt-6.2-sol` or `gpt-6.3-astra` by difficulty, with supported effort from `high` through `ultra`. Favor higher effort for concurrency, persistence, permissions, and integration. Follow [review-docs](../review-docs/SKILL.md) for documentation reviews. Report unavailable settings without changing models unasked.

Honor an explicit base. Otherwise use the remote default branch with `startFromOrigin: true` for independent work. Use the local default without a remote, or the required local integration branch for unpublished dependencies, with `startFromOrigin: false`. Check [T3 repository exclusions](../../../t3.json) before large batches. Keep the shared VST3 SDK outside worktrees and build outputs isolated.

## 5. Launch and confirm

Use `t3_thread_launch` once per independent assignment with `workspaceStrategy.type = "worktree"`, the selected `baseRef` and `startFromOrigin`, and `notifyOnCompletion: true`. Set `modelSelection` if inherited settings differ. Use a stable `clientRequestId` per assignment attempt. Reuse it when the reply is lost. Never substitute `delegate_task`, nested agents, or shell-created worktrees.

Choose one fixed prefix for the thread's primary responsibility when you create it. Set `title` explicitly in `t3_thread_launch` using `icon type · original task ID short title` and set `generateTitle: false`. Use the same Chinese prefixes in both languages.

| Primary responsibility | Prefix |
| --- | --- |
| Discuss requirements | 💬 讨论 |
| Research | 🔍 调研 |
| Design | 🎨 设计 |
| Develop features | 🔵 开发 |
| Fix defects | 🟠 修复 |
| Verify acceptance | 🧪 验收 |
| Review | 🔎 审查 |
| Write documentation | 📖 文档 |

For example, use `🔵 开发 · DS01 幽灵音符`. Keep every original ID, including case and leading zeros. Separate multiple IDs with `、`, as in `🔵 开发 · U87、U88 编排手势`. The prefix identifies the kind of work only. Keep pool IDs, status and links unchanged. Apply this rule to new threads only. Leave existing titles and the T3 theme and source code alone.

Include this rule in every implementation worker's first message.

> **Breaking changes are welcome during Velto's early rapid iteration.** Design the interface that best fits the current requirements. Within scope, change or remove existing commands, fields, signatures, and formats as needed. Unless the user explicitly requires backward compatibility, remove obsolete paths and avoid aliases, wrappers, or fallback branches that serve only older versions. Tell the lead and affected workers promptly what changed and how callers should adapt.

For each new feature, decide whether users need to see and try a new interface or choose how an interaction should work. If so, include the following instruction in the first message to the thread responsible for the design, whether it handles discussion or implementation.

> During design, build an interactive HTML demo using sample data. Place the feature in a realistic Velto workspace alongside the existing controls and content it affects. Include the entry point, relevant elements, mouse interactions and visible results before and after each main operation. Use `html_preview` and then `html_render` to show it in this conversation. Verify that it is visible, tell the user what to try and invite feedback. If it fails to display, retry and report any remaining limitation.

For example, show a chord track in Arrangement with the ruler, MIDI tracks and audio tracks. Let the user move and resize a chord block and see what changes on tracks that follow it. A capability that uses an existing workflow without a new interaction decision, such as adding formats to the export menu, needs no demo. Reuse an existing demo for the same decision. This instruction adds no separate assignment or approval step.

Make each assignment self-contained.

1. Give codes, goals, acceptance examples, and exclusions.
2. Name writable paths, shared files reserved for integration, and dependencies.
3. Agree on inputs, outputs, errors, permissions, and undo semantics where relevant. Identify who needs early notice of interface changes.
4. Specify permitted checks, prohibited actions, and lead-owned verification. Forbid further delegation and unrequested pushes.
5. Request ordered local commit SHAs, exact wiring, test filters, checks actually run, risks, and outstanding verification. Read-only workers return findings and evidence.

Save the returned link as `owner` with `threadId`, `runId`, and `clientRequestId`. Follow with `t3_thread_read` or `t3_thread_wait`. Verify and record the actual model, effort, branch, worktree, and base commit as they become available. Use the exact thread link when reporting a thread to the user.

## 6. Handle delayed and conflicting reports

| Signal | Action |
| --- | --- |
| Several threads remain in preparation | Check T3 activity and Git worktree progress for repeated SDK checkouts. Check Cargo output locks separately. Preserve running processes and worktrees. |
| A failure notice arrives | Compare the reported run with the current run, latest report, and branch commits. A newer run may have resumed. Resolve uncertain ownership before retrying. |
| A completion arrives twice or after integration | Read the report. Compare the run and ordered SHAs with recorded work. Process only new evidence or follow-up commits. Check later runs separately because completion notification covers the first run. |
| Workers give incompatible signatures or replacement commits | Resolve the contract with the affected owners. Record the final signatures, callers, commit order, and withdrawn SHAs before integration. |

## 7. Integrate and verify

Read every completion report with `t3_thread_read`. Check each delivery against its base, assigned files, and current mainline. Compare patches when cherry-picks changed SHAs. Integrate in dependency order, protecting unrelated local edits. Check public command registration, permissions, response fields, client types, UI forwarding, and locale registration wherever a change crosses those boundaries.

For breaking changes, the lead coordinates updates to all affected callers, tests, examples, and bilingual documentation in the same integration. Search for obsolete names and verify that parallel branches have not reintroduced the old interface.

Group work by the changes that can be verified together, their dependencies and risk. There is no fixed batch size. Workers add regressions and run scoped static and formatting checks. As soon as a coherent group is integrated and wired, build and test it together. Test high-risk changes earlier when useful. Do not wait for unrelated work in the pool. Fix failures, rebuild affected targets and rerun the relevant checks.

Build after source changes. Run the relevant Rust test functions and confirm that the intended cases executed and passed. A successful build, an empty filter or an ignored test does not establish that behavior. Include an isolated audio check in every acceptance batch under the current authorization. Use temporary fixtures and settings, check the output signal and report whether audio was rendered to a file or played through a device. Keep GUI tests headless with egui while desktop GUI automation is paused. Respect narrower task restrictions and keep real projects, sessions, device configuration and plug-in permissions separate. Record blocked or untested cases, update the applicable bilingual guides and postmortems, and verify section hashes.

## 8. Report and resume

Keep ordered `workerCommits`, `integrationCommit`, `validatedAtCommit`, `verification`, and `pending` separate. Mark `validated` only after agreed checks pass on the integrated result. If later changes affect the same contract, rerun those checks. Mark replaced work `superseded` with its replacement.

Reassess dependencies after each result. Report by original request number. Distinguish task count from distinct threads, delivered changes from integrated changes, and verified behavior from deferred checks. Group unchanged notifications instead of repeating earlier progress reports.
