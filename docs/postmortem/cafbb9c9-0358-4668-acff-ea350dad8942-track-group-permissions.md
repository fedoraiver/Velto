# A linked mute can clear solo on another track

English | [中文](cafbb9c9-0358-4668-acff-ea350dad8942-track-group-permissions.zh.md)

## Trigger and cause

A contributor can edit track A and mute it. With mute linked to B, the same request can clear B’s solo. Even a contributor allowed to edit both tracks needs project-wide access for that change. Checking only A misses B. Checking only B’s effective solo misses a source row of `solo true` masked by `mute true` when unmuting rewrites both rows.

## Fix

The [managed command check](../../engine/src/session/participants/access.rs) now calls the [group permission check](../../engine/src/edit/track_groups/mix.rs) for each edit. Require every member covered by the active link, including color and relative controls. Inspect declared solo when mute changes. Keep project-wide structure access for group definitions. Compare [definitions during undo](../../engine/src/session/participants/undo.rs) without treating shifted line numbers as edits. See also [dependencies when confirming a preview](62eb8ce7-77ac-4f17-ab80-1c84e1ed49ee-track-group-merge-dependencies.md).

## Checks and limits

The [managed dispatch tests](../../engine/src/session/participants/track_groups.rs) passed with synthetic participants and temporary files. Direct edits, transactions, previews, merge previews and proposals were denied when a member was out of scope. The document, file bytes and both history stacks stayed unchanged. The masked solo case required a global grant. Narrowing a grant also blocked selective undo. These checks exclude sign-in and live collaboration.
