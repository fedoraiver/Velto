# Stale placement replies affect a live Wrapper

English | [中文](3dc8c158-8686-4350-a9ad-f6562a44a5c0-wrapper-placement-replies.zh.md)

## Symptoms and trigger

Cover an editor with a menu, then uncover it while the hide request is still queued. The visible rectangle may be identical to the last one the worker completed. An older poll reporting a closed editor could switch the Wrapper to Parameters before the new placement reply arrived. A mismatched acknowledgement or a rejection for an earlier revision could also switch a live view to External.

## Cause and fix

[The session](../../engine/src/session/plugin_editor.rs) acknowledges that it queued a placement. [The host](../../engine/src/plugins/host/placement.rs) can replace queued positions while a prior move is in flight. The [Wrapper](../../ui/src/wrapper.rs) recorded the queued target as applied and only discarded older polls after receiving the acknowledgement. It treated mismatched success replies as placement failures.

Track the request ticket, latest accepted target and last completed target separately for each view. Compare a new position with the queued target first so an unchanged visible rectangle can supersede a hide. Check the instance, generation, revision and reply shape. Discard stale observations before applying closure or placement errors. A matching later poll must report the editor open, placement complete and no placement error before focus can use that position. Recheck the current visible target at dispatch. Recovery sends no reload or open command.

## Verification and limits

Static inspection confirmed that the enqueue response contains `pending` and that subsequent device status carries `placement_pending` and `placement_error`. The [metadata cases](../../ui/src/wrapper/geometry/delivery_tests.rs) cover a replacement move, returning to the same coordinates after a full queue, mismatched replies and an older poll that still confirms a different editor. They also check that a failed restore neither authorizes focus nor repeats on every poll. The [existing focus case](../../ui/src/wrapper/tests.rs) covers a second obstruction just before focus.

The delivery and focus simulations passed after integration. Real worker timing, Windows focus and the reported plug-in remain unverified. The status reports completion for an instance and generation without echoing a rectangle, so confirmation also depends on request ordering and the current project revision.

Related cases · [Moving a Wrapper or using its controls hides native editors](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.md) · [Native editor placement fails silently between requests](61477cdf-73df-4826-9e52-e9a50e87da2b-native-refresh-failure.md)
