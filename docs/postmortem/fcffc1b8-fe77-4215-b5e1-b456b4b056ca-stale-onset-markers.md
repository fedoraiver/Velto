# Cancelling a failed onset preview could reveal stale positions

English | [中文](fcffc1b8-fe77-4215-b5e1-b456b4b056ca-stale-onset-markers.zh.md)

## Trigger and cause

Accept positions, start another review and lose file access while a page is pending. A denial can arrive before the next snapshot. The preview discarded the pages it had received but kept the previously accepted positions. **Cancel** could then reveal those stale positions. The project revision alone cannot identify a prepared copy or prove current access. Even the same revision and media generation can recur after reconnection.

## Correction

[Snapshot handling](../../ui/src/main.rs) invalidates both sets on disconnect, document replacement or successful preparation. Every snapshot forwards the current generation, including a null value on revocation. The [review state](../../ui/src/arrangement/transients.rs) drops both sets on a failed active page. It checks a fresh request number before processing any reply and validates source identity, page continuity and marker order before extending a prefix. The [remote event handler](../../ui/src/remote.rs) accepts results only from successful replies. Cancelling a valid preview still restores the previous acceptance.

## Verification and limits

The [headless tests](../../ui/src/arrangement/transients/tests.rs) passed for cancellation after denial, a late page after reauthorization with the same guards, an empty generation, a changed fingerprint and a source replacement. `transient_snapshot_events_invalidate_reviews_without_a_revision_change` drove the desktop event handler with synthetic snapshots. The grant takes effect on the desktop when it receives the denial or updated snapshot. Live network delivery and native windows remain unverified. See [cached peaks after a grant change](8bc12ae4-6a9f-4b91-ba33-16704d03db97-waveform-grant-changes.md) and [authorized onset requests](97cc072d-ee7a-4768-8381-4f9d476e64a1-onset-query-dispatch.md).
