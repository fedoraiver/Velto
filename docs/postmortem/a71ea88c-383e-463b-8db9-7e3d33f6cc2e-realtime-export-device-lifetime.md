# Idle release could interrupt a queued realtime export

English | [中文](a71ea88c-383e-463b-8db9-7e3d33f6cc2e-realtime-export-device-lifetime.zh.md)

## Trigger and cause

When playback ended without live notes or input, the session could release an output that a queued export still needed. The idle decision omitted pending device-clocked work. A switch to the background could also interrupt the pass. This differs from [waiting for the final live note and its tail](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.md).

## Correction

[Session mode checks](../../engine/src/session/realtime.rs) count pending realtime reservations as active work. They reject background or sleep transitions and recording starts while a pass is pending. [The queue](../../engine/src/exports.rs) keeps one worker active and releases each terminal reservation. [Stale reservations](../../engine/src/exports/realtime.rs) can expire while another file is ahead of them. Submission requires an active output and never opens a device.

## Verification and limits

Static review followed queue admission, cancellation, stale reservation cleanup and idle release. On macOS arm64, `realtime_export_requires_foreground_or_reserved_mode` passed for all four modes without acquiring a lease. `realtime_export_keeps_only_accepted_requests_live` passed for direct submission, retry and rejection using synthetic replies. Device retention, callback timing and playback resumption still require separate checks.
