# Documentation review tools

English | [中文](tooling.zh.md)

The [review skill](../SKILL.md) uses a local CLI to capture the starting state, check links, and track evidence. Reviewers verify facts and responsibilities. A separate reviewer checks the final text independently.

## Set up a worktree

Use Git, PowerShell 7, Node.js 22.13 or later, and npm. From the worktree root, install the locked dependencies once. Reinstall if the tool's `package.json` or `package-lock.json` changes. The last command runs the tool's tests.

```powershell
$tool = './.agents/skills/review-docs/scripts/check-docs.ps1'
pwsh -NoProfile -File $tool -InstallDependencies
pwsh -NoProfile -File $tool -Test
```

Dependencies, cache, sessions, and test data stay in `tmp/review-docs/`. Normal checks run offline after setup. The script locates its own worktree. From elsewhere, use its absolute path. CLI file arguments resolve from the caller's working directory. The [bilingual checker](../../../../AGENTS.md) has a separate Python environment.

## Start and check a review

Initialize before editing. Repeat `--scope` to select both files in a pair, select a directory containing both, or omit the option for a full review. Each path must match a document in the inventory. At least one selected document must require content review.

`init` saves the starting Git status and diffs. In `baseline.json`, `snapshots` maps each existing in-scope document path to its Base64-encoded working copy, including uncommitted edits. The default comparison base is the initial HEAD, or `null` before the first commit. An empty commit alone leaves that default unchanged. An explicit `--base` must resolve to a commit. Start a new session if it moves or stops resolving.

```powershell
$init = pwsh -NoProfile -File $tool init --scope docs/guide.md --scope docs/guide.zh.md | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw $init.error }
$session = $init.sessionPath
pwsh -NoProfile -File $tool check --session $session --record
pwsh -NoProfile -File $tool report --session $session
```

Run `python tools/doc_sync.py --list` separately. In editing mode, use the model to translate changed sections in context, verify both versions, then run `python tools/doc_sync.py --write docs/guide.md` for this pair. Run `python tools/doc_sync.py` to verify all pairs. In check-only mode, skip translation and `--write`. Session commands such as `init` and `check --record` still write review data under `tmp/review-docs/`.

## Record real assignments and results

Use the actual actor, model, and effort from [delegation](delegation.md). This example assigns a reviewer to check two descriptions of `set_tempo` against the command definition. Adapt it to the work you did. A declaration cannot prove that an agent ran or read a file.

```json
{
  "schemaVersion": 1,
  "type": "assignment",
  "actor": "guide-reviewer",
  "scope": ["docs/guide.md", "docs/guide.zh.md"],
  "evidence": [{"path": "engine/src/api.rs", "reference": "Command::SetTempo arguments"}],
  "role": "reviewer",
  "execution": {"model": "gpt-6.3-astra", "effort": "medium", "forkTurns": "none"}
}
```

Save one UTF-8 JSON object at `tmp/review-docs/review-input.json` before running `record` below. Repeat with the next event after each successful append. Record the content review and independent review separately. Recheck after edits and request the strict report when all work is in.

```powershell
$inputPath = Join-Path (Get-Location) 'tmp/review-docs/review-input.json'
pwsh -NoProfile -File $tool record --session $session --input $inputPath
pwsh -NoProfile -File $tool check --session $session --record
pwsh -NoProfile -File $tool report --session $session --require-complete
```

- Every `record` input needs `schemaVersion` 1, `type`, a named `actor`, and a nonempty `scope` of specific repository-relative document paths in the session. Supply at least one `evidence` item with an existing file `path` and a precise `reference`. Evidence paths resolve from the worktree root. Files under top-level `tmp/`, `target/`, and `node_modules/` are ineligible. The tool captures the current `hash` and checks any provided value.
- `assignment` and `delegation` require `role` (`editor`, `reviewer`, `independent_reviewer`, or `links`) and `execution` as shown above. Inside `execution`, optional `availableModels` and `availableEfforts` arrays must include the actual values. Optional `requestedModel` and `requestedEffort` must match them. Every role requires `gpt-6.3-astra`. Select effort by difficulty. An editor cannot serve as the independent reviewer.
- A `content_review` requires a prior `reviewer` assignment or delegation for the same actor covering the entire submitted scope. An `independent_review` requires the same for `independent_reviewer`. Neither closes a delegation.
- A `return` inherits the role of the latest delegation for that actor covering all returned files. Only the returned files count as handed back. Reviewer and independent reviewer returns count toward their respective coverage. Editor and link returns provide neither kind of review coverage.
- Reviews and returns include `result` (`no_findings`, `findings`, or `unverified`) and a `findings` array. Use an empty array for `no_findings` and at least one entry for `findings`. Each entry needs `severity` (`constraint`, `suggestion`, or `unverified`) and a `message`. Optional `resolved` is a boolean. For each file, the report includes all findings from the latest effective review or return for each actor and review kind. Record results separately when they differ by file.
- A manual `exclusion` needs a `reason`. After the latest applicable exclusion, someone other than the decision maker must confirm each excluded document with a current `independent_review` or `independent_reviewer` return.
- When evidence changes, review again. If the conclusion still holds, the original reviewer may append a `reconfirmation`. Set `eventId` to the `id` of the original review or return. Include its full scope, current evidence, and a `reason`. Preserve the frozen `baseline.json` and the append-only chain in `events.jsonl`.

## Commands and results

| Command | Purpose |
| --- | --- |
| `init [--scope path] [--base ref]` | Capture the baseline and reading list. |
| `check --session id-or-path [--record]` | Check current files. Only `--record` appends the result. |
| `record --session id-or-path --input JSON` | Append one validated event from a file. |
| `report --session id-or-path [--require-complete]` | Summarize checks, review coverage, findings, and exclusions. |

All four commands accept `--workspace`. Standard output holds one JSON response. Diagnostics go to standard error. Success includes `schemaVersion`, `command`, `session`, and `sessionPath`. CLI errors include `error`. Exit code `0` indicates success, `1` indicates check failures or an incomplete strict report, and `2` indicates an argument, dependency, session, or input error.

In `check`, `discoveredDocuments` counts all inventory entries, even exclusions. `parsedDocuments` counts the files the tool parsed. `checkedDocuments` counts the source files it checked, including files outside the scope that link to a reviewed document. In `report`, the last recorded check appears under `mechanical.result`. Check `mechanical.status` for staleness.

The tool sets `complete` to true only if the recorded check is current and passes. Each file in `coverage` needs content review or a valid exclusion, plus independent confirmation. Check for pending delegations. Inspect `content.status` and `content.findings` separately. An unverified review can block completion. Unresolved `constraint` and `unverified` findings in `content.findings` block completion. A finding that appears only in a superseded review no longer blocks that file. Suggestions alone do not.

## Limits

The [implementation and tests](../scripts/) cover local Markdown links, GitHub-style anchors, inbound links, skill structure, Git diff whitespace, and event validity. External URLs remain unverified. The checker does not rewrite documents, run their commands, start Velto, or commit changes.

Generated `.i18n.yaml` records and license texts appear in `exclusions` with reasons. They need no content snapshot or individual confirmation. Handwritten provenance such as `SOURCES.md` and `ATTRIBUTION.md` stays in scope for factual and link checks. Preserve attribution and license wording.
