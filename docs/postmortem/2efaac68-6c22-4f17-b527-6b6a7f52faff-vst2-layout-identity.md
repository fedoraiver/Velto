# A rejected VST2 layout hides the processor identity

English | [中文](2efaac68-6c22-4f17-b527-6b6a7f52faff-vst2-layout-identity.zh.md)

## Evidence and cause

Of 31 reported failures, 22 VST2 modules exceeded the supported input or output layout and five declared instruments with audio inputs. The [VST2 probe](../../engine/src/plugins/host/vst2/mod.rs) read the identity but required a successful host role check to return it. The cache retained just an error. Retrying with a longer deadline cannot change the host limits.

## Correction

The probe reports a validated identity and signed input and output channel counts before checking eligibility. The [shared check](../../engine/src/plugins/diagnostics.rs) still accepts zero or two input channels and one to sixteen stereo output pairs. Instruments must have no audio inputs and must accept MIDI. The host still checks the live configuration after state restoration.

[Catalog and cache handling](../../engine/src/plugins/mod.rs) keeps the failure and display identity together. A failed class cannot displace a usable duplicate. [New placements](../../engine/src/session/plugin_history/devices.rs) reject a known unsupported VST2 pin, and [host lookup](../../engine/src/plugins/host/mod.rs) excludes modules with errors. Existing instances, undo and unpinned placeholders remain available. Legacy records cannot supply the lost identity or counts without a new authorized scan.

## Checks and limits

[Metadata tests](../../engine/src/plugins/tests/scan_reports.rs) cover malformed counts, stereo boundaries, instruments with inputs, cache reload, duplicate precedence and a rejected project edit. [Host lookup tests](../../engine/src/plugins/host/tests.rs) check that an identity with an error cannot resolve a pin. Targeted formatting and whitespace checks passed. The integrated scan report and host lookup tests passed. No native module or audio device was used. The actual channel counts of the affected binaries remain unverified.

See also [Missing scan stages on timeout](4a4aa743-7c35-410b-953a-637a0525d361-native-scan-deadlines.md).
