# Snapshot tag validation broke non-Windows engine builds

English | [中文](0a49b5de-aab2-4041-abcc-dd8d8a364008-portable-snapshot-tags.zh.md)

## Symptom and cause

On Apple Silicon, `cargo build --locked -p velto-engine -p velto-ui --bins` built the GUI but the engine failed with `E0425`. [Snapshot tags](../../engine/src/session/version_retention.rs) check every slash-separated component for reserved Windows names. The [name check](../../engine/src/session/backups.rs) used only string operations, but `#[cfg(windows)]` removed it on other targets.

## Fix and verification

Compile the name check on every target. Keep Windows path handling conditional. Skipping the check on other systems would accept tags such as `release/Con.txt` that cannot be stored as ordinary files on Windows.

Both binaries built for `aarch64-apple-darwin`. The [tag tests](../../engine/src/session/version_retention/tests.rs) rejected nested aliases before opening Git for both creation and deletion, and created and removed a valid tag in a temporary repository. The checks did not run on Windows or Linux.
