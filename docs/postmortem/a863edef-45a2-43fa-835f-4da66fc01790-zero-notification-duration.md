# Keep message history when bubbles are disabled

English | [中文](a863edef-45a2-43fa-835f-4da66fc01790-zero-notification-duration.zh.md)

## Requirement change

The previous control had a 0.1-second minimum. The new setting accepts zero to suppress temporary bubbles across the desktop. Simply shortening expiry would still draw a newly queued bubble for one frame because expiry was checked before insertion.

## Behavior and checks

[Preferences](../../ui/src/preferences.rs) uses the same 0–5 second range for editing and loading, with a 0.1-second step and 0.5-second default. [Notifications](../../ui/src/notifications.rs) clears all visible and pending bubbles at zero before painting or requesting an expiry repaint. It counts new history entries so duplicate diagnostics in the same batch stay suppressed. Raising the duration does not replay the backlog. Required confirmations and progress use independent controls.

All three `zero_duration_` [simulations](../../ui/src/notifications/tests.rs) passed. They covered the setting and its serialized value, root and detached viewports, expiry repaint, diagnostic deduplication and re-enabling. No user settings file or native window was opened.
