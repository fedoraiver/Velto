---
name: review-docs
description: Review or improve Velto documentation, check factual accuracy and ownership, remove redundant prose, and translate paired English and Simplified Chinese sections using the model. Use for documentation audits, cleanup, or explicit review-docs requests. Respect check-only scope.
---

# Review and improve Velto documentation

English | [中文](SKILL.zh.md)

Review and improve the maintained documentation in the current Velto worktree. By default, review the whole project and fix issues supported by evidence. Honor any narrower scope or check-only request. Ordinary code edits do not trigger a repository-wide review.

1. Read [Scope and evidence](references/scope.md) and [Tooling](references/tooling.md). Before anyone edits, the lead starts a session to capture the baseline, identifies each document's owner and runs the mechanical checks. All reviewers use that baseline.
2. Follow [Delegation](references/delegation.md). Every subagent uses `gpt-6.3-astra`. Choose reasoning effort for each task by difficulty. In editing mode, assign each file to one editor. Choose an independent reviewer who has made no edits in this session.
3. Apply the [review rules](references/review-rules.md). In editing mode, use the model to translate changed sections directly between English and Simplified Chinese. In both modes, verify meaning against the source, including conditions, failure cases, and responsibilities. Scripts only check structure, links, changes, and records.
4. Follow [Validation and delivery](references/validation.md). Record evidence, recheck affected inputs after changes, and report coverage, corrections, open findings, and unverified areas. Keep earlier events intact. Do not change product behavior or commit automatically.
