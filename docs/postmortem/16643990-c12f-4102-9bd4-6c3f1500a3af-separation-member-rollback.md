# A late package conflict must roll back every selected stem

English | [中文](16643990-c12f-4102-9bd4-6c3f1500a3af-separation-member-rollback.zh.md)

## Trigger and cause

A separation can publish several files for one project edit. A conflict after the second file appears can leave earlier members behind if each write commits independently. A replacement belonging to another writer can also prevent cleanup of the remaining files. The original occupied-destination check covered a failure before the second publication. It could not demonstrate rollback after both renames.

## Correction

The [transaction](../../engine/src/transaction.rs) validates distinct generated members and stages one candidate document. The [session](../../engine/src/session/managed.rs) retains the previous text and resource index. [Package publication](../../engine/src/package_workspace/freeze.rs) uses exclusive writes and keeps a physical receipt for each file. Acceptance checks every expected digest against one project and manifest. Only a successful commit installs the media and adds an undo step.

On failure, walk receipts in reverse order. Recheck the workspace, directory and file before removal. Keep a foreign replacement, report that conflict and continue checking the other receipts. Restore the text and manifest through their original guards. See [Windows creation times after a rename](12933363-c1ec-41ff-b52f-969e9f942619-freeze-rollback-timestamp.md) and [interrupted package installation](d9c1d90a-cb0f-4662-9971-09fdd830f51d-interrupted-package-install.md).

## Verification and limits

The [marker regressions](../../engine/src/session/media/separation/tests.rs) inject a concurrent file after both members appear and compare package bytes, project text, index, revision, prepared media and history. A separate case replaces the second member and checks that cleanup still removes the first. Both cases passed individually on macOS arm64 using temporary packages and metadata only. Power loss, actual WAV processing and concurrent native applications remain unverified.
