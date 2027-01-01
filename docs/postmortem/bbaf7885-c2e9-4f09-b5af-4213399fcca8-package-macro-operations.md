# Package review rejected parameter macro and track version edits

English | [中文](bbaf7885-c2e9-4f09-b5af-4213399fcca8-package-macro-operations.zh.md)

## Trigger and cause

A manifest containing a single `edit_parameter_macro` or `edit_track_version` failed review even with `project.write` and no edit revision. The [package validator](../../tools/packages.py) checked its own operation list before installation. The [transaction decoder](../../engine/src/transaction.rs) accepted both edits, but the validator omitted them from its list.

## Correction and verification

Allow both names. Submit a parameter macro definition change on its own. A track version edit can share a batch with ordinary edits. The engine still checks the complete transaction, including writes to `macro:` addresses, and [rechecks plug-in permissions](../../engine/src/automation/mod.rs) against the current targets.

Static comparison confirmed both names in the decoder. The [manifest regression](../../tools/test_packages.py) checks accepted edits, missing permissions, nested revisions and mixed batches. The [transaction tests](../../engine/src/session/parameter_macros/tests.rs) cover atomic rejection. The isolated manifest test passed with synthetic JSON. This check did not run the transaction tests or install a package.

See also [Rust action permissions](72e25067-51d0-4d01-a015-30d2f655fc39-rust-action-grants.md).
