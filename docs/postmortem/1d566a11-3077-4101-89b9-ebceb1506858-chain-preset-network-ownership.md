# A linear preset could append to a mixer network source

English | [中文](1d566a11-3077-4101-89b9-ebceb1506858-chain-preset-network-ownership.zh.md)

## Trigger and cause

A track can have ordinary inserts after a [mixer network](../mixer-network.md) takes control of its main output. The original chain capture rejected network tracks, but preview and apply checked only the routing and insert layout of the proposed project. [Network validation](../../engine/src/edit/network.rs) intentionally permits extra inserts on a source. Skipping the optional output mapping could therefore leave a valid network and still append the preset to a track outside the supported workflow.

## Correction

The [chain editor](../../engine/src/edit/chain_presets.rs) now checks network membership before capture and before constructing the destination edit. It rejects both the source and generated tracks. Preview explains the problem without issuing a confirmation. Applying repeats the same check before publishing state. This leaves the network editor's own rules unchanged.

## Verification and limits

The [regression](../../engine/src/session/chain_presets/tests.rs) `network_source_and_generated_track_reject_both_save_and_append` passed on macOS arm64 with synthetic metadata. For both kinds of track, a blocked request did not write project text, add undo history, create destination state or add a library entry. Native devices and interactive network editing remain unverified.

Related case · [Keeping ARA archives out of chain presets](abb80566-ab7b-42dd-97eb-fa1ea7828cea-chain-preset-archive-ownership.md)
