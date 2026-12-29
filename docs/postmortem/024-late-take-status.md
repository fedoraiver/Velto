# 024 · An old recording reply can change a new take

English | [中文](024-late-take-status.zh.md)

## Symptoms and reproduction

To reproduce, cancel a take and immediately start another on the same connection. Deliver an old status reply before the new start returns its ID.

## Cause and fix

A late active reply can assign the wrong ID. A late inactive reply can clear the new take. Discard a reply if its original request was queued before the new take started. Invalidate outstanding input on a connection change. Keep follow-transport timestamps under engine control.

## Checks and limits

`clock_metadata_follow_requests_omit_client_timestamps_and_show_status` injects an older `active: true` reply for take 10 before take 17 receives its ID. The ID stays unset until the current reply arrives. The test omits the full cancel and restart sequence and real device timing.

Source · [recording.rs](../../ui/src/keyboard/recording.rs) · `1a8892c`

Related cases · [023](023-audition-held-trigger.md)
