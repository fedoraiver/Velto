# Rechecking Rust actions after a manifest reload

English | [中文](f6e04c12-b592-4125-a83e-f0572c1e9034-rust-manifest-reload.zh.md)

## Requirement and risk

Adding Rust actions to the [local manifest](../automation.md) introduced a new approval requirement. A binary digest alone says nothing about which permissions or MCP exposure the operator approved. Two changes have different symptoms. Editing a permission can remove every user action on reload. Replacing a binary with one of the same size can leave an action listed even though the next call fails.

## Which checks can be reused

The [registry](../../engine/src/automation/registry.rs) checks the digest of the exact manifest bytes before parsing. It can skip hashing a Rust binary again on a periodic reload only while the catalog is healthy and the path and manifest digest match. It still checks the [file and its size](../../engine/src/automation/registry/extensions.rs). The [worker](../../engine/src/scripts/rust.rs) reads and verifies the bytes it will execute on each call.

On a reload error, the [engine](../../engine/src/automation/mod.rs) retains only built-in actions and changes the catalog generation. It rejects outstanding jobs from the old generation before accepting their replies. Restoring the original manifest requires fresh file checks because the catalog was invalid. A separate check protects the [original desktop grant for deferred work](b383084b-2226-472a-872c-a7019dca6593-deferred-draft-authority.md).

## Verification and limits

On Windows x64, all five applicable [manifest tests](../../engine/src/automation/registry/tests.rs) selected by `rust_manifest_` passed. An isolated engine loaded the [WebAssembly example](../../examples/rust-extension/src/lib.rs), a delayed Python action and a macro. Adding `project.write` to the Rust action removed the exposed MCP tool on reload and invalidated the pending Python job. The original permissions returned after the reviewed files were restored.

A same-size change to the WebAssembly file blocked execution. Adding a space to the manifest then triggered revocation. The user actions stayed unavailable until both the original manifest and binary were restored. The macro still ran and one undo restored the project text. The Unix-only parent directory symlink test and revocation during a running native DLL call were outside this check.
