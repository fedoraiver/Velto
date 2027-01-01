# A kept draft returns after undo restores the saved text

English | [中文](2428f7f1-676b-43df-80ac-38b49f84942e-retained-draft-baseline.zh.md)

## Symptom and cause

Keeping a gain edit and undoing it to the original value cleared the dirty indicator. Reopening with the same credential brought the old edit back. The engine failed to distinguish the in-memory revision marker from the presence of a saved copy.

## Correction

[Draft management](../../engine/src/session/drafts.rs) tracks the saved copy separately. Returning to the base with no private resources removes that actor's obsolete copy. A failed removal keeps a visible error and dirty state. The [protected manifest](../../engine/src/session/draft_store.rs) also records the original resource inventory digest. A changed resource base restricts a restored delta to an isolated copy.

## Verification and limits

`returning_to_the_base_does_not_resurrect_a_previously_kept_draft` reproduced the stale edit and passed after the fix. `retained_note_history_cannot_replace_a_different_resource_base_on_reopen` passed with a simulated baseline mismatch. Both tests used temporary storage. Production account protection was not exercised.

## Keeping undo steps across saves

The shared workspace requirement changed the cleanup rule. Saving or undoing back to the saved contents can leave valid undo and redo steps. [The journal](../../engine/src/session/drafts/journal.rs) records the current contents, the saved base and the retained stacks separately. The dirty indicator follows the difference from the saved state. A zero step limit can discard history while still retaining the draft.

An empty read-only view could also stay on the old saved version after another participant published a change. [View refresh](../../engine/src/session/drafts.rs) advances that view only when it has neither local changes nor retained steps. It reads the published head, keeping unpublished edits private.
