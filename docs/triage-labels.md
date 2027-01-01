# Triage labels

English | [中文](triage-labels.zh.md)

For the triage queue, list open Issues only. If the user names a PR, triage its changes and discussion directly. Confirm the object type before changing labels. Use the exact GitHub label names below and write all Issue and PR updates in English.

## Choose the next action

| State | When to use it | Next action |
| --- | --- | --- |
| `needs-triage` | A maintainer needs to assess a new or updated report. | Check scope and decide who can act. |
| `needs-info` | The reporter must supply missing information before assessment can continue. | Ask for the specific evidence. Return to `needs-triage` when it arrives. |
| `ready-for-agent` | The goal, scope, and acceptance criteria are clear enough for an agent to work independently. | Hand off the relevant evidence and checks. |
| `ready-for-human` | A person needs to perform the work. | Identify the action that requires a person, such as a listening test on a particular device. |
| `wontfix` | A maintainer has decided against further work. | Record the reason in the open Issue before closing it. |

After triage, an Issue has one [type label](issue-tracker.md) and one state from this table. When the state changes, replace the old state and preserve the type and unrelated labels. When renaming a label, keep this table and the repository's GitHub labels in sync.

## Mark work ready for review

When the implementation covers the Issue's scope and is ready for review, link the PR and the Issue under **Development** on GitHub. Add `ready-for-review` to both. This additional marker leaves the triage state in place. With [automatic closing](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/managing-repository-settings/managing-auto-closing-issues) enabled, merging the linked PR into the default branch closes the Issue. Check the resulting state before any follow-up.
