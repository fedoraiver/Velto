# An abandoned ARA launch could leave a remembered decision

English | [中文](9fed7934-9834-475b-b854-aba404a546fc-ara-trust-cancellation.zh.md)

## Trigger and symptoms

The launch task could save a pending decision before discovering cancellation. The next matching request could skip confirmation even though the session never accepted the launch.

## Cause and fix

The [permit](../../engine/src/plugins/trust.rs) checks pinned files and holds the revocation lock during submission. The [ARA state machine](../../engine/src/session/ara/open.rs) returns the unpublished permit with the launch result. Only the owning session can commit it after rechecking the clip, generation, owner and source. Dropping an abandoned result discards its choices.

## Checks and limits

The [synthetic store tests](../../engine/src/plugins/trust/tests.rs) simulate cancellation and a discarded late reply, then require a new decision. They do not change the user's trust records or use a vendor module. The [desktop approval policy](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.md) remains a separate requirement.

The [control regression](../../engine/src/session/ara/open.rs) uses two channels to hold a successful reply until after close. The wrong clip and a focus action leave the task running. A matching close moves it to the drain slot and discards its late result. A clip ID and a unit value stand in for the media source and worker.

Both the permit check and `plugin_trust_ara_close_discards_a_successful_launch_before_commit` passed. After close, the temporary list was empty and the next request asked again.
