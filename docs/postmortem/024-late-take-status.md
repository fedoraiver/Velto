# 024 · An old recording reply can change a new take

English | [中文](024-late-take-status.zh.md)

## Symptoms and reproduction

Cancel a take, start another immediately and deliver a stale take ID from the old request last. Inspect the request timestamp and connection epoch.

## Cause and fix

An inactive response describes the take that requested it. Ignore replies queued before the current start. Invalidate outstanding input on a connection change. Keep follow-transport timestamps under engine control.

## Checks and limits

`clock_metadata_follow_requests_omit_client_timestamps_and_show_status` covers simulated requests and late status. Check that the next take remains active. This says nothing about recorder latency or real device clocks.

Source · [recording.rs](../../ui/src/keyboard/recording.rs) · `1a8892c`

Related cases · [023](023-audition-held-trigger.md)
