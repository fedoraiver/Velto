# Tracking work in GitHub Issues and pull requests

English | [中文](issue-tracker.zh.md)

Use the Velto repository's GitHub Issues for requirements, defects, and product decisions. Keep the goal, scope, key decisions, and acceptance evidence in the Issue. Describe the implementation, tests, and review in the pull request (PR).

**Write all Issue and PR content in English.** This includes titles, descriptions, drafts, comments, review summaries, inline feedback, replies, and closing notes. Use the [domain terminology](domain.md). Preserve exact identifiers, logs, and quoted diagnostics when needed, with the explanation in English. The repository's Markdown documentation remains bilingual.

## Find or create an Issue

1. Before changing code, dependencies, or build configuration, search open and closed Issues by feature, dependency, or failure. For a user-specified number, check its state and scope directly. Issues and PRs share numbers. Confirm which object you found.
2. Reuse an open Issue only if its goal or acceptance criteria cover the work. Record progress there, even for maintenance finished in one session.
3. Use a closed Issue as history only. Leave it closed and add no comments. For follow-up work, use a relevant open Issue or create one. Cite the closed number in the open Issue body and explain the relationship, for example `Follow-up to #123. The fix covers playback but leaves seek recovery unresolved.`
4. If no open Issue fits, create one for an independent requirement, a defect that needs reproduction or regression evidence, or work that needs separate acceptance, coordination or a decision record. Follow explicit requests to track work.

Answer questions and read-only requests directly. Deliver routine maintenance directly when no open Issue applies and no follow-up or separate tracking is needed. Use a review report for routine documentation checks, corrections, and link cleanup. Apply the same criteria to any separate problem discovered during review.

## Choose one type label

State the problem or goal directly in the title. Choose one type according to the current deliverable. After triage, keep one type and one [triage state](triage-labels.md) on each Issue. Preserve other applicable labels.

| Type | When to use it | What the body should cover |
| --- | --- | --- |
| `bug` | Actual behavior differs from what was expected. | Reproduction steps, actual and expected results, regression check |
| `enhancement` | A feature, improvement, refactor, or integration has a defined outcome. | Goal, scope, dependencies, acceptance criteria |
| `proposal` | Maintainers need to decide whether to adopt a change. | Problem, alternatives, trade-offs, open decision |
| `exploration` | Research, a feasibility check, or a prototype should answer a question. | Question, method, evidence, completion criteria |

A pending proposal normally carries `proposal` and `needs-triage`. An agent can take an `exploration` marked `ready-for-agent` when the question, method, and completion criteria are clear.

Once maintainers accept a proposal and confirm its scope, change the open Issue to `enhancement` or create an implementation Issue. In the latter case, record the decision and link the new Issue in the still-open proposal before closing it as completed. For an already closed proposal, follow the closed-Issue rule above.

## Review and delivery

Link the PR to the Issue it covers and follow the [review marking rules](triage-labels.md). In the PR, describe what changed, how to verify it, and any remaining risk. Before handoff, update the open Issue with the actual outcome, checks run, outstanding verification, and links to available PR checks or reports.

## Repository and commands

Check `git remote -v` and confirm Velto's target repository before using a connected GitHub tool or authenticated `gh`. If the target or connection is unavailable, explain the limitation and keep an English draft in the response. Do not guess the destination or start a separate local tracker. Publish only when authorized.

In PowerShell, set `$repo` to the verified `OWNER/REPOSITORY` and `$number` to the confirmed Issue number. Pass `--repo` explicitly. For multiline descriptions and comments, save the English text in a UTF-8 file, set `$body` to its path, and pass `--body-file $body` to preserve line breaks.

Search both states for related work. For the triage queue, list only open Issues. [`gh issue list`](https://cli.github.com/manual/gh_issue_list) returns up to 30 results by default. If you reach that limit, narrow the search or increase `--limit` before concluding there is no match.

```powershell
gh issue list --repo $repo --state all --search "playback" --json number,title,body,state,labels,url
gh issue list --repo $repo --state open --label needs-triage
gh issue view $number --repo $repo --json number,title,body,labels,comments,state,url
```

| Action | Command |
| --- | --- |
| Create a report | `gh issue create --repo $repo --title "Playback stops after seeking" --body-file $body --label bug --label needs-triage` |
| Add an update | `gh issue comment $number --repo $repo --body-file $body` |
| Replace the state | `gh issue edit $number --repo $repo --remove-label needs-triage --add-label needs-info` |
| [Close](https://cli.github.com/manual/gh_issue_close) after recording completion | `gh issue close $number --repo $repo --reason completed` |
| Close after recording a `wontfix` decision | `gh issue close $number --repo $repo --reason "not planned"` |

In a skill, "publish to the tracker" means create an Issue in the verified repository. "Fetch related tickets" means read their bodies, labels, and comments. Use the user-level `triage` skill when available and apply this repository's label mapping.
