# Stale placement replies affect a live Wrapper

English | [中文](3dc8c158-8686-4350-a9ad-f6562a44a5c0-wrapper-placement-replies.zh.md)

## Symptoms and trigger

Cover an editor with a higher panel, then uncover it while the hide request is still queued. The visible rectangle may be identical to the last one the worker completed. An older poll reporting a closed editor could switch the Wrapper to Parameters before the new placement reply arrived. A mismatched acknowledgement or a rejection for an earlier revision could also switch a live view to External.

## Cause and fix

[The session](../../engine/src/session/plugin_editor.rs) acknowledges that it queued a placement. [The host](../../engine/src/plugins/host/placement.rs) can replace queued positions while a prior move is in flight. The [Wrapper](../../ui/src/wrapper.rs) recorded the queued target as applied and only discarded older polls after receiving the acknowledgement. It treated mismatched success replies as placement failures.

Track the request ticket, latest accepted target and last completed target separately for each view. Compare a new position with the queued target first so an unchanged visible rectangle can supersede a hide. Check the instance, generation, revision and reply shape. Discard stale observations before applying closure or placement errors. A matching later poll must report the editor open, placement complete and no placement error before focus can use that position. Recheck the current visible target at dispatch. Recovery sends no reload or open command.

## Verification and limits

Static inspection confirmed that the enqueue response contains `pending` and that subsequent device status carries `placement_pending` and `placement_error`. The [metadata cases](../../ui/src/wrapper/geometry/delivery_tests.rs) cover a replacement move, returning to the same coordinates after a full queue, mismatched replies and an older poll that still confirms a different editor. They also check that a failed restore neither authorizes focus nor repeats on every poll. The [existing focus case](../../ui/src/wrapper/tests.rs) covers a second obstruction just before focus.

The delivery and focus simulations passed after integration. Real worker timing, Windows focus and the reported plug-in remain unverified. The status reports completion for an instance and generation without echoing a rectangle, so confirmation also depends on request ordering and the current project revision.

## Follow-up during title drags

The native content was observed trailing the frame during a drag. The desktop waited for a reply before offering another position and synchronized a full snapshot between requests. Both steps could delay delivery. No per-stage timings identify how much delay came from the desktop, engine, worker or Windows.

In `caf42be5`, the [desktop connection](../../ui/src/remote.rs) replaces an unsent placement for the same instance in its bounded queue. It can send up to four consecutive placements between synchronizations and preserves the order of ordinary commands. On release, even a return to the last applied position must supersede a pending move or hide. If the queue is full, invalidate the old confirmation and schedule another attempt without blocking the UI.

Only the latest ticket can establish the queued target. Filter stale polls per instance so another editor can still settle. The host retains one move in flight and one replacement per slot. A successful move covers the replacement only if the desktop, revision and entire surface match. A failed move leaves the replacement pending. Focus still requires a later status and a visible current target.

Static review traced these branches through the `placement_burst_` connection tests, the `drag_release_` host and delivery tests and `backpressure_on_release_invalidates_the_in_flight_hide_until_resubmission`. These simulations passed after integration. They check ordering and recovery. Measuring the visible gap during a real drag requires separate timing evidence.

Related cases · [Moving a Wrapper or using its controls hides native editors](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.md) · [Native editor placement fails silently between requests](61477cdf-73df-4826-9e52-e9a50e87da2b-native-refresh-failure.md)
