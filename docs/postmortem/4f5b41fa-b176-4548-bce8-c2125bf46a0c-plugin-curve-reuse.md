# Reusing a curve bypasses checks on its destination

English | [中文](4f5b41fa-b176-4548-bce8-c2125bf46a0c-plugin-curve-reuse.zh.md)

## Symptom and cause

Placing a retained curve on a plug-in parameter could bypass the permission checks for adding a curve instance directly. Checking only the stored resource's type missed the destination supplied by the caller.

## Correction

[Participant checks](../../engine/src/session/participants/local.rs) reconstruct the requested curve placement and validate the actual destination. [Script checks](../../engine/src/automation/mod.rs) require `plugins.write` for a plug-in target. An ordinary parameter keeps its existing requirements.

## Verification and limits

`script_curve_reuse_requires_plugin_write_only_for_plugin_targets` and the participant permission tests passed with simulated data. The tests opened no plug-in binary.
