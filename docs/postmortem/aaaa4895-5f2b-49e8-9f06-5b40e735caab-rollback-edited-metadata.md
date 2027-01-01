# A failed rollback could remove media used by a later edit

English | [中文](aaaa4895-5f2b-49e8-9f06-5b40e735caab-rollback-edited-metadata.zh.md)

## Failure and cause

A draft added a media member. After Velto installed the working text, a second writer changed only the title. Publication then failed before the outer package changed. Rollback protected the new title and kept the previous text, but deleted the media that the edited project still referenced.

The [rollback loop](../../engine/src/package_workspace/draft/publish.rs) used a digest comparison to decide whether to keep dependencies. A digest mismatch tells us that the bytes changed. It says nothing about which members the new text references.

## Fix and verification

Velto rolls back the most recent write first. If it cannot undo a write to the project text, link list or resource manifest, it leaves earlier writes and their available backups in place. This conservative rule also covers unreadable or invalid edits. An ordinary failure with no interference still removes the new member. Restoring a previous owner's retired manifest is a separate step. If that fails, Velto reports the failure and still attempts the rollback. For the separate case of a change in manifest ownership, see [Saving a project ID blocked both draft recovery and package saves](9913a464-98b6-41e0-878f-526a7a60c2a9-resource-manifest-identity.md).

On Windows, [the concurrent title test](../../engine/src/package_workspace/draft/publish/tests.rs) reproduced a missing member before the fix. After the fix, `later_title_edit_keeps_the_new_member_and_the_original_preimage` checked the unchanged package bytes, original text backup, later title and media, then reopened the saved copy and verified the recovery candidate separately. [The failed commit test](../../engine/src/package_workspace/draft/tests.rs) covered an invalid later edit and a clean rollback. Both tests passed with temporary files.

These checks exercise a reported failure. They leave abrupt termination between member and metadata writes, power loss and direct saves racing with another writer unverified.
