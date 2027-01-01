# An interrupted resource installation blocks reopening the saved package

English | [中文](d9c1d90a-cb0f-4662-9971-09fdd830f51d-interrupted-package-install.zh.md)

## Trigger and symptom

Stop publication after a new resource reaches the working tree and before the manifest or project text selects it. A second resource index awaiting a header change can produce the same problem. The outer package still passes validation, but the old checkout has an extra file. Interrupted temporary writes inside the inventory can block opening too.

## Cause and fix

[Publication](../../engine/src/package_workspace/draft/publish.rs) installs dependencies before metadata. If publication fails while the engine is running, it can restore rollback copies. After an interruption the previous reader could not distinguish installed but unreferenced members from unrelated files.

[Private staging](../../engine/src/package_workspace/staging.rs) keeps temporary writes outside the checkout on the same volume. Before installing a member, the engine records [evidence](../../engine/src/package_workspace/install.rs) tied to the original workspace location, owner marker, directories, member path, file identity and bytes. A receipt identifies the original location. It grants no permission to access media, publish changes or recover a draft.

The [recovery inventory](../../engine/src/package_workspace/recovery/snapshot.rs) still checks every extra member. If an unselected member has no matching receipt, opening fails. A receipt permits only a separate extraction of the verified saved package. The incomplete tree cannot supply a draft or authorize deletion. A [direct session](../../engine/src/package_workspace/recovery.rs) keeps the earlier workspace locked. Managed recovery rechecks the evidence before the owner can preserve the entire directory.

## Verification and limits

The [installation tests](../../engine/src/package_workspace/draft/publish/tests.rs) stop after installing media or an opaque blob, leave temporary files outside the checkout, and change a receipt or replace a member with identical bytes. The [identity tests](../../engine/src/package_workspace/draft/tests/identity.rs) interrupt the transition between two resource indexes. The [recovery tests](../../engine/src/package_workspace/recovery/tests.rs) check that unrelated entries, aliases and changed permissions still block recovery.

The temporary regressions passed on Apple Silicon, including [opaque ARA archive staging](../../engine/src/package_workspace/draft/tests/ara.rs), both sides of the manifest switch and receipt permission changes. They reproduce the files left at each boundary. They do not simulate power loss, run plug-ins or cover Windows file sharing. Manually relinking media and purging resources have separate write paths.

Related cases · [Closing a window leaves a package that cannot reopen](fc273f1b-bfc1-49ac-801a-47134331eeab-legacy-draft-recovery.md) · [A direct save can publish another editor's text](9fe6ce27-bbf6-44bd-b36b-d6e727f49874-direct-save-source.md)
