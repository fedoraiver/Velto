# Resources disappear on the first desktop connection

English | [中文](0210a872-6f7c-490a-b907-92abb32afb8f-managed-catalog-race.zh.md)

## Symptom and cause

The desktop submitted its identity on a private pipe and immediately fetched `describe` over another channel. The engine could still return a restricted catalog, which the UI kept for the connection.

## Correction

[Remote initialization](../../ui/src/remote.rs) waits for a successful view sync before requesting the catalog. If the client received a challenge and the first sync returned `denied`, retry the sync up to five times, 10 ms apart. Never replay a write.

## Regression and limits

`delayed_identity_precedes_catalog_and_never_replays_a_write` simulates late identification and a lost response. Native process scheduling remains unverified.
