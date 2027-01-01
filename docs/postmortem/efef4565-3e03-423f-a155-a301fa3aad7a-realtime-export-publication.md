# Revocation between approval and realtime export publication

English | [中文](efef4565-3e03-423f-a155-a301fa3aad7a-realtime-export-publication.zh.md)

## Trigger and cause

Disarming the input after a final authorization reply could still leave a file at the destination. The worker relied on that reply and a reference to the old stream statistics. The session could change the monitor before the worker claimed publication. A disconnect could also wait in the control queue while the session polled a finished job.

## Correction

The [worker](../../engine/src/audio/realtime_export/writer.rs) flushes and syncs the temporary file and checks plug-in deadlines. The [session](../../engine/src/exports/realtime.rs) takes back the file, checks the snapshot, [original grant](b383084b-2226-472a-872c-a7019dca6593-deferred-draft-authority.md), input, stream counters and cancellation, then publishes without overwriting in the same control turn. The session sends no final authorization reply to the worker.

The [socket reader](../../engine/src/main.rs) drops its sole strong reference before queuing disconnect. A weak reference lets the session reject an observed disconnect even while cleanup is pending. [Changing the monitor](../../engine/src/session/devices.rs) invalidates the stream generation immediately, including disarming and rearming the same track. Restore access through a fresh request.

## Verification and limits

Static review traced the only realtime destination rename to the session. The first build failed with `E0500` because the same closure borrowed the session for validation and the audio port for installation. Finishing validation before borrowing the port kept both checks intact. The engine, UI and protocol tests then compiled on macOS arm64. The in-memory checks `realtime_export_disconnect_before_cleanup_and_reconnect_deny_publication` and `realtime_export_monitor_requires_current_permissions_and_owner` passed for disconnect, connection number reuse, cancellation and input ownership. Actual socket closure, driver loss, file publication and the callback regression `realtime_export_never_borrows_a_replaced_monitor_ring_on_the_same_arm` remain unverified. A peer failure that the socket reader has yet to observe cannot be detected by the weak reference.
