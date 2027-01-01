# Keeping ARA archives out of chain presets

English | [中文](abb80566-ab7b-42dd-97eb-fa1ea7828cea-chain-preset-archive-ownership.zh.md)

## Trigger and cause

An ARA archive and an ordinary plug-in state stream can occupy the same [content store](../../engine/src/plugin_state/resources.rs). The byte count and digest establish content integrity. They do not establish which object owns the bytes. A state reference can match an archive bound to another clip, and a copied archive can outlive its original binding.

## Correction

Before saving or importing a chain, the [session](../../engine/src/session/chain_presets.rs) compares both component and controller digests against the current project's [ARA bindings](../../engine/src/ara_archive.rs). The [library](../../engine/src/session/chain_presets/library.rs) also rejects streams starting with `VELTARA1`, including when no clip still claims them. It checks the bytes again when preparing the destination. No plug-in is needed to establish these boundaries.

## Verification and limits

Both [chain tests](../../engine/src/session/chain_presets/tests.rs) passed on macOS arm64. `bound_archive_digest_is_rejected_even_without_an_envelope` binds ordinary bytes to a synthetic clip. `rejects_ara_envelopes_mismatched_state_and_non_library_paths` supplies the archive marker without a binding. Neither case opens a real document or verifies native restoration.

Related case · [A linear preset could append to a mixer network source](1d566a11-3077-4101-89b9-ebceb1506858-chain-preset-network-ownership.md)
