# Why keeping or discarding a draft appeared to do nothing

English | [中文](2fadb2fd-018e-4b19-97ee-21f03fc4ada3-close-feedback.zh.md)

## Incident and impact

A user with unsaved edits tried to close the project in Simplified Chinese. **Keep my draft** left the dialog open with an English project ID error. **Discard my draft** briefly disabled the buttons, then showed a different English error in the same place. The user could not tell whether either click had registered or what to do next.

The engine rejected both requests. The recording shows no successful keep, discard or commit. It cannot establish whether a previous recovery copy existed. A user who assumes the draft is safe may force the application to quit. A user who commits to get past the dialog may publish work they meant to keep locally. Neither outcome was reported.

## Evidence from the recording

The recording was decoded to stills at 30 frames per second. Frame numbers start at zero.

| Frames | Visible evidence |
| --- | --- |
| 0 and 30 | The prompt already says `A persistent project ID is required to keep a draft.` Repeating the action leaves the same text visible. |
| 123 | **Discard my draft** is pressed. The previous message is still visible. |
| 125 and 126 | A Chinese waiting message replaces the previous error. **Cancel** changes to the longer **Stay open** label for about 67 ms. |
| 127 onward | The buttons are available again and the message becomes `Finish active work before discarding the draft.` |

The stills establish that text changed rapidly. They cannot establish that two lines were painted on top of each other. The generic busy reply did not identify the activity that blocked this particular request.

## How the design failed

The dialog offered two ways to leave without publishing. Each depended on a condition the interface did not explain.

- **Keep** required a persistent project ID even for a local draft of the starter Sketch. The default package has no such ID. Requiring a commit to establish one would publish pending edits. See [local recovery for temporary project IDs](5523598c-e7cd-4dc6-88e5-8d74109127e5-temporary-package-draft.md).
- **Discard** reused the engine shutdown check. An idle MIDI connection or catalog discovery could block a draft replacement. Even when a genuine blocker existed, the engine discarded its specific reason. See [checking discard separately from shutdown](d7b71ee9-8615-441b-81bc-331f3bf65aea-discard-workspace-blockers.md).
- **Feedback** relied on exact English string matches. The [Chinese resource](../../assets/locales/draft-close.zh-CN.json) lacked both diagnostics. The [close dialog](../../ui/src/titlebar/close.rs) also replaced the message and changed a button label immediately on send. Checking only successful requests or translated button labels missed the failure path.

## Changes and prevention

1. Test the default project before its first save. Keep, close and reopen a temporary copy, compare its contents, then discard and reopen again. Verify the package stayed byte-for-byte intact. Reject a replacement file at the same path and never restore a previous identity's grants.
2. Define the scope of each destructive action. The engine rechecks whether **Discard my draft** can affect another editor when handling the request. If ownership is uncertain, the dialog offers to keep the workspace and leave. Exercise both an idle resource and a real blocker, verify the reason, then clear the blocker and retry.
3. Treat every failure message as part of the localized interaction. Test engine replies in both languages, including an unfamiliar message. In Chinese, show a translated explanation and keep the original diagnostic available on hover.
4. Keep the feedback area and **Stay open** label stable. Preserve the previous error during a quick retry. Show progress only after 200 ms. Check fast failure, a slow reply, a stale reply and disconnection. The [request handling](../../ui/src/remote.rs) must deliver the matching synchronized view before a successful close can proceed.

## Verification and limits

All 62 targeted engine checks and 16 [desktop simulations](../../ui/src/titlebar/close/tests.rs) passed. The [temporary-package cases](../../engine/src/session/drafts/tests/close.rs) exercised retention, discard, retry, replacement and concurrent changes. The UI checks compared translated messages and button positions across frames. No live project, physical device or real plugin was used. Windows composition and font rendering still need a native visual check.
