# The managed desktop kept an active input after losing access

English | [中文](29ed4e50-96e8-4389-b850-81d45a68c189-managed-input-revocation.zh.md)

## Symptom and cause

After another manager restricted the desktop, later commands failed permission checks while the input, monitor and pending take could continue. [Participant updates](../../engine/src/session/participants.rs) changed the grant and client context without revisiting the work owned by the original connection. Regranting access could leave that old take available to save.

## Correction

After a successful store update, install the live grant and [check the original input owner](../../engine/src/session/devices.rs). Loss of the verified desktop binding, global scope or `devices` disarms the input. With device access intact, loss of `files` or `edit` unsubscribes and discards the take without stopping monitoring. Recheck ownership on reconciliation and participant removal too. Failed grant writes must return before touching live state. See also [Desktop audio permission reporting](5edb8127-c127-4145-ae89-df28cf225d9f-desktop-audio-permissions.md) and [Shared monitoring ownership](413a9fc4-b848-41e8-94bc-5db7b040f980-shared-monitor-ownership.md).

## Verification and limits

On macOS arm64, [`managed_grant_changes_stop_only_the_original_owners_unauthorized_work`](../../engine/src/session/audio_recording/package_tests.rs) passed with temporary policy storage and a written marker. It exercised a refused change to the last managing owner, an unrelated same-name manager, viewer and revoked roles, restricted scope, each missing capability and reauthorization. The discarded ID could not publish. The checks used no account store, microphone or running desktop.
