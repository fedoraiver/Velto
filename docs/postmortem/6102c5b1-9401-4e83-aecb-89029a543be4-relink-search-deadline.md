# A search could expire during the last file check

English | [中文](6102c5b1-9401-4e83-aecb-89029a543be4-relink-search-deadline.zh.md)

## Trigger and cause

A check at request entry could pass just before the 120-second deadline. File verification or staging could finish after expiry. Checking cancellation only between directory entries could also force the worker to finish reading a large file.

## Correction

[Directory search](../../engine/src/media/relink.rs) checks cancellation and expiry during both passes on the same handle. [Preview replies](../../engine/src/session/media/relink.rs) recheck the ticket after assembling results. [Publication](../../engine/src/session/media/relink/publication.rs) checks before staging and before each exclusive move. A failed final check rolls the batch back in reverse order. A conflicting file must survive rollback alongside the backup. See [interrupted resource installations](d9c1d90a-cb0f-4662-9971-09fdd830f51d-interrupted-package-install.md).

## Verification and limits

[The expiry and collision tests](../../engine/src/session/media/relink/tests.rs) set the deadline directly, cancel a worker and insert a competing file after the first link move. They check the original manifest, both external markers, revision and history. The checks passed on macOS arm64. They do not measure cancellation latency or simulate a process crash.
