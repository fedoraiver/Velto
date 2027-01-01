# A rejected Session View selection cleared the existing selection

English | [中文](c8bd3142-34e2-4af0-832d-c6de1b60a90d-session-view-selection.zh.md)

## Requirement and failure

Session View shows the existing clips on each track in order. Selecting a track or placement uses the same session selection as Arrangement. It should leave a local note selection or marquee intact if the request never reaches the queue.

The [matrix panel](../../ui/src/session_view.rs) cleared both selections as soon as a click produced a request. Another panel could win the frame, or the desktop queue could be full. In either case the engine still had the previous selection while the desktop had discarded its local detail.

## Fix

Keep the proposed request for one pass. [Desktop dispatch](../../ui/src/plugin_launch.rs) consumes it once, compares it with the outgoing command and clears the local selection only after the matching send succeeds. A new pass discards any unused proposal. Enqueueing does not imply that the engine has accepted the selection.

## Verification

The [headless matrix tests](../../ui/src/session_view/tests.rs) check that a click preserves note IDs while selecting the intended placement UID. The [bounded channel test](../../ui/src/remote.rs) exercises another command winning, a full queue and a successful retry. Native window docking and a disconnect after enqueueing remain unverified.

See also [Late score replies reached a reopened dialog](fcc68620-b981-4b5f-9401-88a93bcfa592-score-dialog-replies.md).

The initial simulated input run also exposed [unhandled texture updates in headless tests](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md). The matrix and [docking fixtures](../../ui/src/layout/session_view.rs) now clear those updates after each frame.

On Windows, both preference checks passed. Three of the nine desktop checks passed on the first run. The six affected by texture updates passed on the rerun, along with the other three, with their original assertions intact.
