# Following a selection exposes another actor's window data

English | [中文](fe41c10f-83b4-4f55-afdb-466a81439725-following-private-windows.zh.md)

## Symptom and cause

A client could put private data in its window description. A follower could read the raw payload through the context API, including through a chain of followed connections. Filtering snapshots alone missed this path.

## Correction

[Client contexts](../../engine/src/session/client_context.rs) limit selection sharing between actors to identifiers found in the published document. Window details remain within the authenticated identity. A private track cannot become visible through a follow.

## Verification and limits

`following_another_actor_shares_only_published_ids_and_never_window_payloads` passed with simulated connections, a unique marker and a private track. It checks both direct and chained follows. No live desktop was used.
