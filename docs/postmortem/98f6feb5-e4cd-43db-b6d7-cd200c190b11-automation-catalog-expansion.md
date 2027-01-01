# Compiling the combined automation catalog exceeds the macro recursion limit

English | [中文](98f6feb5-e4cd-43db-b6d7-cd200c190b11-automation-catalog-expansion.zh.md)

## Trigger and diagnosis

At `69d14e06`, compiling the engine for tests and building it normally on Apple silicon both stopped in [the capability catalog](../../engine/src/automation/mod.rs). Rust reported `recursion limit reached` while expanding `json_internal!`. The UI and protocol could compile separately. Neither of those builds exercises the engine's catalog.

The individual branches fit within the compiler's expansion limit. Combining parameter macros, modulation, VCAs, mix snapshots, track versions and track groups put more fields into one `json!` invocation. Its expansion must process the remaining fields recursively. The failure happens before any client can request the catalog.

## Correction

Build the initial object through the MIDI fields. Assign the next ten properties in order, with separate expansions for the chain presets, plug-in interfaces, piano overlay, limits, workers and Rust extensions. Apply the macOS editor restrictions after assigning those properties. This keeps the original keys, values and permission boundaries without changing the crate's recursion limit.

## Verification and limits

On both platforms, reconstructing the ten properties from `73fea3fc` gave the same ordered tokens as the original object. The macOS editor adjustment stayed byte-identical. The regression `session::automation::combined_capabilities_keep_project_controls_and_host_permissions` checks the project operations, write permissions and properties on both sides of the split. It inspects JSON without opening devices or loading plug-ins.

On Apple silicon, the locked offline test compilation and build of the engine, UI and protocol passed at `73fea3fc`. All 73 named checks passed once, including the new catalog regression. The original 11 UI and protocol results were repeated on the fixed revision and counted once. Windows verification of this revision and a combined check with the realtime export, hosted freeze and separation changes remain pending.

## MIDI and plug-in capabilities

Combining the MIDI processor chain, MIDI console and Windows trust commands added fields to the same catalog. In the [combined constructor](../../engine/src/automation/mod.rs), build the MIDI, device and keyboard sections separately and apply the macOS editor restrictions last. The catalog test at `153e23fa` passed on Apple silicon with additional checks for the MIDI chain, console access, MIDI Learn, MIDI write permission and trust history. This checks discovery only. No device or plug-in was opened.
