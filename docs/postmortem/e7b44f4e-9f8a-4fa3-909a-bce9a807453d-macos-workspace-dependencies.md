# Locked builds need direct macOS dependencies

English | [中文](e7b44f4e-9f8a-4fa3-909a-bce9a807453d-macos-workspace-dependencies.zh.md)

Combining the Manager, private storage and worker branches left the lock graph incomplete. A crate already used by another package was still unavailable to the engine. Add target-specific direct dependencies and preserve the Windows features. Update the lockfile for all three packages together. The Manager depends on rustix and tempfile, the protocol on cc and local, and the engine on libc, Objective-C, CoreMIDI and cc.

[`Cargo.toml`](../../engine/Cargo.toml) · [`Cargo.toml`](../../manager/Cargo.toml) · [`Cargo.toml`](../../protocol/Cargo.toml) · [`Cargo.lock`](../../Cargo.lock)

`cargo build --workspace --offline --locked` passed on Apple silicon. Windows still requires its own build.
