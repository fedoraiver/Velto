# A later effect group could hide the monitored instrument

English | [中文](d94b0cd5-b94a-4dae-91f5-4e867de74727-realtime-export-instrument-slot.zh.md)

## Trigger and cause

A sidechain effect and a first-slot instrument can occupy separate groups on one track. If the effect group came first in the prepared list, checking only the first matching group could admit a monitored instrument unable to receive audio. Group order follows resolution of the required instances and can differ from insert order.

## Correction

[Realtime export preparation](../../engine/src/plugins/host/offline.rs) matches the monitored track and insert position zero across all groups. It checks the paired device format and reported inputs. An instrument there must support the VST2 audio input path and expose at least one input. Each required chain still needs separate approval. See [Sparse plug-in routes](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.md).

## Verification and limits

On macOS arm64, `realtime_export_monitor_checks_slot_zero_across_groups` passed for both group orders, a different track, zero inputs and a VST2 instrument with inputs. The test uses metadata tuples. Native plug-ins, sidechain signals and audible results remain unverified.
