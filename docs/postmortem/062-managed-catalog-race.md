# 062 · Resources disappear on the first desktop connection

English | [中文](062-managed-catalog-race.zh.md)

## Symptom and cause

The desktop submitted its identity on a private pipe and immediately fetched `describe` over another channel. The engine could still return a restricted catalog, which the UI kept for the connection.

## Correction

[Remote initialization](../../ui/src/remote.rs) waits for the first successful view sync before requesting the catalog. Retry only a challenged initial sync with a pending identity. Never replay a write.

## Regression and limits

`delayed_identity_precedes_catalog_and_never_replays_a_write` simulates late identification and a lost response. Native process scheduling remains unverified.
