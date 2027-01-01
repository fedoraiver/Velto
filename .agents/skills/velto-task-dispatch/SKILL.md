---
name: velto-task-dispatch
description: Use only on explicit user invocation or under the user's continuing authorization in this same conversation. Coordinate Velto task registration, dependencies, authorized assignments, integration, and status reports.
---

# Dispatch Velto tasks

English | [中文](SKILL.zh.md)

The main thread owns the task pool, cross-module decisions, mainline updates and final acceptance. Module leads integrate features in parallel. Platform leads verify how those features work together on each platform. Side chats stay within their requests. Follow the latest user decisions and [Velto development rules](../../../AGENTS.md).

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

Run `git rev-parse --path-format=absolute --git-common-dir` and read `velto-task-pool.json` in the returned directory. Only worktrees of the same clone share this file. Across machines, the main thread maintains the authoritative pool. Module and platform leads send assignments, receipts and results under the original IDs for the main thread to record. Check for an existing coordinator before initializing a missing pool with authorization. Never overwrite an unreadable pool.

Use the [read-only checker](scripts/check_pool.py) from the project root. Substitute the current batch or IDs from the request, launch receipts, and worker reports.

```powershell
python -B .agents/skills/velto-task-dispatch/scripts/check_pool.py
python -B .agents/skills/velto-task-dispatch/scripts/check_pool.py --batch "<batch>"
python -B .agents/skills/velto-task-dispatch/scripts/check_pool.py --expect "<id-1>" "<id-2>"
```

The summary counts all tasks and lists unfinished rows. Filters include completed rows. Exit 1 flags missing requested IDs, an unmatched batch, or a dependency cycle. Exit 2 signals invalid input. Inspect `unresolved` even on exit 0. An external condition such as `user` can mean a deliberate pause. Investigate unknown references before scheduling affected work.

The checker sees only the pool. After interruption or missing records, compare T3 launch receipts, `t3_thread_list` for this project, and Git. Use `t3_thread_read` for matching IDs. If the work already has an owner, reconcile the existing assignment when authorized. A missing row alone never justifies another launch.

## 3. Record and schedule

- Use `tasks[].code` as the sole stable string ID. Preserve case and leading zeros. Match by goal too. Record `title`, `scope`, `needs`, `owner`, `status`, and acceptance criteria. Keep original request numbers in `feedbackNumber` and group related items with `batch`.
- Give independent results separate assignments. Closely coupled items sharing the same edits may use one assignment with multiple codes. Track acceptance for each. Preserve the original worker, commits and evidence when assigning integration responsibility.
- Parallelize against agreed signatures. Distinguish a required code dependency in `needs` from an integration dependency in `integrationNeeds`. For required code, confirm the base contains the prerequisite integration commit. Uncommitted edits do not transfer.
- **Run independent groups in parallel.** When capacity permits, the lead must run multiple ready groups at once. This applies to development, integration, review and verification. Check dependencies, current owners and available capacity first. Reuse active assignments. For each new assignment the user has authorized to run in a separate thread, follow section 5 and share the top-level thread link. As capacity opens, start the next ready group.
- Only the main thread writes the project pool. Record assignments and their request IDs before launch and persist each receipt as it arrives. Recheck the latest file, reconcile concurrent edits, preserve unrelated rows, `workflow`, top-level `scope`, and unknown fields, then replace atomically. Use `--expect` to read back the affected codes before reporting registration.

### Parallel module integration

Group ready tasks by dependency and the parts of the code they change. Check the pool for current owners and results before assigning a lead. Reuse existing assignments and activate only the groups needed for the authorized work.

- **Feature workers** implement their assigned behavior, add regression cases and send the module lead their commits and integration requirements.
- **Module leads** merge deliveries in dependency order on short-lived integration branches in separate worktrees. Resolve local conflicts and wire the module into shared files, including commands, permissions, protocol types, UI events and translations. Schedule builds with the platform lead, run authorized regressions, fix failures and update bilingual guides and postmortems. Hand off an integrated commit with the results and any unverified items.
- **The main thread** agrees on contracts with affected leads and resolves disputes. Assign one editor per overlapping section. Different groups may edit disjoint sections of the same file on their own branches. For a shared prerequisite, have one owner commit it first, then give all consumers that same commit. Check behavior across modules even when Git reports a clean merge.

Use the task pool as the source of truth for batch membership, platform assignments and individual owners. A previous assignment does not authorize a new launch.

## 4. Choose the model and worktree

Honor explicit settings. Under Velto's standing selection use `gpt-6.2-sol` or `gpt-6.3-astra` by difficulty, with supported effort from `high` through `ultra`. Favor higher effort for concurrency, persistence, permissions, and integration. Follow [review-docs](../review-docs/SKILL.md) for documentation reviews. Report unavailable settings without changing models unasked.

Honor an explicit base. Otherwise use the remote default branch with `startFromOrigin: true` for independent work. Use the local default without a remote, or the required local integration branch for unpublished dependencies, with `startFromOrigin: false`. Check [T3 repository exclusions](../../../t3.json) before large batches. Keep the shared VST3 SDK outside worktrees and build outputs isolated.

### Cross-platform integration

The main thread coordinates the participating platforms. For each platform, check the pool and reuse its existing lead. If a new top-level thread is needed and authorized, launch it under section 5 and share its link. Each platform lead schedules authorized work, merges deliveries and resolves conflicts. The lead builds and tests the result and fixes failures. The lead decides whether the platform passes and reports that decision. The main thread makes the final decision. Preserve the limits on tests, data access, pushes and releases.

Start each cross-platform batch from the latest complete mainline commit containing the shared prerequisites. Record the full commit and tree IDs in the pool and verify both IDs on each participating machine before dispatch. Give each platform its own integration branch, worktree and build directory. For follow-up work that depends only on local changes, use the platform integration commit containing those prerequisites. Record that commit and tree too. Verify the assigned IDs in every new worktree before editing. If a branch began elsewhere, preserve its work and coordinate the move with its current owner.

**Keep available machines working as groups deliver.** During authorized execution, check capacity at the start of each batch, after each delivery, when resources become available and before ending the turn. Any platform with the prerequisites and capacity can lead a shared integration, adapt code or fix regressions.

1. **Check each machine.** Compare the pool with active threads, available resources and the commits each group needs. Check who owns the work and which edits overlap. A delivery triggers this check even while another platform is still testing.
2. **Assign ready work immediately.** Reuse the existing platform lead, resuming its thread if idle. Follow sections 3 and 5 to assign independent groups under their original IDs while authorized work and capacity remain. Continue during platform checks and before the final merge without waiting for a user reminder.
3. **Confirm the handoff.** Check the receiving thread for actual progress before reporting a group as started. If any machine stays idle while work remains, record why, who will follow up and what event will trigger another check. Use the existing completion notification or agree who will report that event to the main thread. Reassess when it occurs.

Keep the candidate under test unchanged. Use a separate worktree and build directory for each new candidate. While a build slot is busy, continue independent wiring, conflict resolution and static checks as resources allow.

Module leads implement common code once and share the same commits with all participating platforms. Platform leads integrate those commits with their platform adaptations, resolve platform conflicts and report failures to the responsible owners. The main thread coordinates cross-platform changes. Each handoff includes the base, ordered commits, resulting commit and tree IDs, checks, results and remaining gaps.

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

Keep every original ID, including its case and leading zeros. Separate multiple IDs with `、`. The prefix identifies the kind of work only. Keep pool IDs, status and links unchanged. Apply this rule to new threads only. Leave existing titles and the T3 theme and source code alone.

Follow this rule for messages you send and include it in the first assignment message to every worker. T3 sends automatic completion notifications separately. Keep `notifyOnCompletion: true`.

> Use the same rule for local and cross-machine collaboration. For progress updates, interface coordination, blockers and delivery reports to a running lead or peer, set `mode: "steer"` explicitly in `t3_thread_send`. Do not omit `mode` or rely on `auto`. Use `mode: "queue"` only when the message is intended for the next turn. Check `delivery` after each send. `steered` means the message was directed to the current turn. It does not confirm that the recipient read it. If `queued` was unexpected, use `t3_thread_read` to check the active run and locate the original message using the receipt's `runId` and `messageId`. Report it as queued and avoid duplicate sends.

Also include this rule in every implementation worker's first message.

> **Breaking changes are welcome during Velto's early rapid iteration.** Design the interface that best fits the current requirements. Within scope, change or remove existing commands, fields, signatures, and formats as needed. Unless the user explicitly requires backward compatibility, remove obsolete paths and avoid aliases, wrappers, or fallback branches that serve only older versions. Tell the lead and affected workers promptly what changed and how callers should adapt.

For each new feature, decide whether users need to see and try a new interface or choose how an interaction should work. If so, include the following instruction in the first message to the thread responsible for the design, whether it handles discussion or implementation.

> During design, build an interactive HTML demo using sample data. Place the feature in a realistic Velto workspace alongside the existing controls and content it affects. Include the entry point, relevant elements, mouse interactions and visible results before and after each main operation. Use `html_preview` and then `html_render` to show it in this conversation. Verify that it is visible, tell the user what to try and invite feedback. If it fails to display, retry and report any remaining limitation.

No demo is needed when an existing workflow covers the change and users have no new interaction to choose. Reuse an existing demo for the same decision. This instruction adds no separate assignment or approval step.

Make each assignment self-contained.

1. Give codes, goals, acceptance examples, and exclusions.
2. Name the module and platform leads, dependencies, writable paths and exact sections each owner may change in shared files. Identify who will integrate the result and resolve overlapping edits.
3. Agree on inputs, outputs, errors, permissions, and undo semantics where relevant. Identify who needs early notice of interface changes.
4. Specify permitted checks, prohibited actions and verification reserved for each lead. Workers cannot delegate further. Module and platform leads may coordinate only authorized assignments. Register new assignments with the main thread before launch and follow the thread authorization rules above. Forbid unrequested pushes.
5. Request ordered local commit SHAs, exact details of how the components connect, test filters, checks actually run, risks, and outstanding verification. Read-only workers return findings and evidence.

Save the returned link as `owner` with `threadId`, `runId`, and `clientRequestId` for a new task. For an existing task, record integration assignments and their receipts separately under its original ID. Follow with `t3_thread_read` or `t3_thread_wait`. Verify and record the actual model, effort, branch, worktree, and base commit as they become available. Use the exact thread link when reporting a thread to the user.

## 6. Handle delayed and conflicting reports

| Signal | Action |
| --- | --- |
| Several threads remain in preparation | Check T3 activity and Git worktree progress for repeated SDK checkouts. Check Cargo output locks separately. Preserve running processes and worktrees. |
| A failure notice arrives | Compare the reported run with the current run, latest report, and branch commits. A newer run may have resumed. Resolve uncertain ownership before retrying. |
| A completion arrives twice or after integration | Read the report. Compare the run and ordered SHAs with recorded work. Process only new evidence or follow-up commits. Check later runs separately because completion notification covers the first run. |
| Workers give incompatible signatures or replacement commits | Resolve the contract with the affected owners. Record the final signatures, callers, commit order, and withdrawn SHAs before integration. |

### Review queued notifications in batches

During authorized execution, the main thread reviews its own T3 message queue at each batch handoff, when resuming work and whenever notifications accumulate. Status checks remain read-only. Keep `notifyOnCompletion: true` and the messaging rules in section 5.

1. **Identify the notices.** Page through `t3_queue` with `list` before making changes. Use `read` with each candidate's `queuedRunId`. Keep user and collaborator messages, including those intentionally left for the next turn.
2. **Verify the outcome.** For automatic thread notices, use `t3_thread_read` to match the source thread, reported run and any later runs against the pool and commits. For background commands, check the corresponding result. Confirm the outcome was handled and recorded. Keep new evidence, unresolved failures or blockers, and anything unprocessed or uncertain.
3. **Remove only confirmed duplicates or superseded automatic notices.** Recheck each item immediately before using `t3_queue` with `cancel` and its original `queuedRunId`. Skip changed or missing items. Never cancel by position, age or title. Leave active work, builds and the merge queue untouched.
4. **Check the result.** List the queue again. Report confirmed removals, remaining counts and reasons for keeping items. Distinguish new arrivals and items that left the queue independently.

## 7. Integrate and verify

Read every completion report with `t3_thread_read`. Check each delivery against its base, assigned files, and current mainline. Compare patches when cherry-picks changed SHAs. Integrate in dependency order, protecting unrelated local edits. Check public command registration, permissions, response fields, client types, UI forwarding, and locale registration wherever a change crosses those boundaries.

For breaking changes, the module lead updates all affected callers, tests, examples and bilingual documentation in the same integration. The main thread coordinates changes across modules. Search for obsolete names and verify that parallel branches have not reintroduced old interfaces.

### Prepare Cargo dependencies before offline builds

When an authorized task needs a crate missing from any participating machine, the main thread coordinates a separate online preparation step. Respect explicit network restrictions. Keep the candidate under test and the shared build settings unchanged.

1. **Check the manifest and lockfile.** If `Cargo.toml` and `Cargo.lock` already cover the required dependencies, keep both files unchanged and proceed to fetching. For new dependencies, the main thread follows section 1, updates `Cargo.toml` in an isolated candidate and lets Cargo update `Cargo.lock` there. Review changes to direct and transitive dependencies, avoid unrelated upgrades and share the reviewed commit with all participating platforms.
2. **Fill each cache.** Use the same reviewed lockfile on every build machine. Where dependencies are missing, run `cargo fetch --locked` with network access limited to dependency preparation. If a build wrapper enforces offline mode, run dependency resolution and fetching separately from the build. Keep the reviewed lockfile unchanged.
3. **Verify offline.** Resume builds and authorized tests with `--offline --locked` on all participating platforms. If preparation is blocked, report the affected platform, dependency and specific restriction or error. Continue independent work.

### Local merge queue

Automate local conflict checks, candidate assembly and authorized checks. Until automation is available, apply the same rules manually. The queue grants no additional permission to test, access data, push or release.

1. **Admit small batches.** Group work by dependencies, risk and shared checks without a fixed batch size. Record each module's original IDs, base, ordered commits, changed paths, dependencies, risk and verification evidence. Check the actual changes and outstanding interface work. Combine independent low-risk changes. Verify high-risk changes to project saves, real-time audio or plug-in state separately.
2. **Test combinations early.** In isolated worktrees, apply ready changes in dependency order to the latest agreed target. Check for textual conflicts and incompatible behavior. When capacity allows, test A, A+B and A+B+C in parallel against the same base. Identify each candidate by its commit and tree IDs.
3. **Isolate failures.** If A passes but A+B fails, remove B from the queue and send the failure evidence to the affected leads. Hold dependents of B. If C is independent of B, form and verify A+C. Discard results for superseded combinations. Recheck corrected changes against the current target.
4. **Advance in order.** Keep the target branch under one writer. Before advancing it, verify that the target and queued commits still match the tested combination. Rebuild and recheck affected candidates after a change. Only the main thread advances the mainline after the required checks below pass.

### Platform verification and final acceptance

Start each batch as soon as its prerequisites are ready. While one module fixes a failure, other groups can integrate, review or verify independent work. Wait only for a required change, build or shared resource.

1. **Review in parallel.** Run independent patch reviews and static checks while preparing bilingual guides and postmortems. Stay within the authorized assignments. Developers add regression cases and run scoped static and formatting checks. Assign both editions of each document and their synchronization record to one editor. Record verification results as they arrive.
2. **Coordinate builds on each platform.** Platform leads limit concurrent builds to available CPU, memory and disk capacity. Isolate build directories across candidates. Within a verification stage, build once per candidate, platform and configuration and share the matching test binaries across groups.
3. **Run independent checks in parallel.** Split silent regression tests by module against the same integrated revision and matching build. Isolate fixtures, settings, ports and outputs. Run checks separately when they compete for resources or distort measurements. Each group reports the revision, build, cases run, results, risks and gaps.
4. **Match coverage to risk.** Test high-risk changes early and thoroughly. Cover normal use, failures and recovery. Examples include changes to project saves, the audio engine and plug-in state. Use focused checks for low-risk UI changes. Keep all required checks and respect existing authorization limits.
5. **Verify each platform branch.** Each lead maps the evidence to each task's criteria and reports the platform result. Within this stage, reuse results when the tested behavior, dependencies and conditions still apply. Fix failures promptly. After a fix or later change, rebuild affected targets and rerun failed and affected checks, including checks across modules.
6. **Merge and verify across platforms.** For cross-platform batches, the main thread merges the platform branches into a final candidate. It resolves conflicts with the affected leads. Verify the same final commit and tree IDs on every participating machine. All platforms must rebuild and rerun the authorized regressions in parallel on that exact revision, even if the individual branches passed. If the merged code changes, repeat this step on the new commit.

Build after source changes. Run the relevant Rust test functions and confirm that the intended cases executed and passed. A successful build, an empty filter or an ignored test does not establish that behavior. Include an isolated audio check in every acceptance batch under the current authorization. Use temporary fixtures and settings, check the output signal and report whether audio was rendered to a file or played through a device. Keep GUI tests headless with egui while desktop GUI automation is paused. Respect narrower task restrictions and keep real projects, sessions, device configuration and plug-in permissions separate. Record blocked or untested cases, update the applicable bilingual guides and postmortems, and verify section hashes.

## 8. Report and resume

Keep ordered `workerCommits`, `integrationCommit`, `validatedAtCommit`, `verification`, and `pending` separate. Mark `validated` only after agreed checks pass on the integrated result. If later changes affect the same contract, rerun those checks. Mark replaced work `superseded` with its replacement.

For cross-platform work, report each platform's branch results separately from its post-merge results. The main thread grants final acceptance only when all required platform reports cover the same merged commit and tree and all required checks pass. If any required platform is unavailable, mismatched, failing or missing required evidence, record the gap and keep final acceptance pending.

Reassess dependencies after each result. Report by original request number. Distinguish task count from distinct threads, delivered changes from integrated changes, and verified behavior from deferred checks. Group unchanged notifications instead of repeating earlier progress reports.

For each active group, report its task IDs, machine, lead, stage, existing thread links and any blockers. Count parallel reviews of the same task as one group. If ready work is waiting, explain what prevents each available machine from taking it and when to reassess.

Measure the time from delivery to mainline integration. Count distinct task IDs accepted per batch, merge conflicts and rework attempts. Report missing observations explicitly. Use these results to adjust group size and build concurrency.
