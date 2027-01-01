# A track ID triggered a false alarm in the host recovery test

English | [中文](03d78613-2aa2-47b5-a5c9-7ca5d25c9a38-host-status-track-id.zh.md)

## Why the test failed

After an approved restart, the [recovery test](../../engine/src/plugins/host/tests.rs) searched the entire serialized status for `"keys":` and `initial`. When [host status](../../engine/src/plugins/host/mod.rs) began reporting load by track, the fixture's track ID became the property `track_load.keys`. The test failed even though the public instance omitted the private editor events.

## Correct the assertion

Keep the track named `keys` to exercise the collision. Check that the restarted instance reports its editor closed and omits both `keys` and `initial`, even as null fields. Separately compare the track's generation list and mapping byte count with the replacement worker. This also detects stale load data after a restart. The public response is unchanged.

## Verification and limits

On Windows x64, `auxiliary_metadata_and_failed_delay_survive_denied_then_approved_restart` failed at the same assertion both alone and alongside other tests. With only the test changed on top of `b18e3b20`, the case passed alone and in the seven-test run covering recovery, idle release and concurrent meter reads. The fixture uses a silent worker and synthetic state. It cannot verify native editor input or a vendor's state restoration.

Related case · [Fixed bus maps rejected sparse plug-in routes](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.md)
