# Keep message history when bubbles are disabled

English | [中文](a863edef-45a2-43fa-835f-4da66fc01790-zero-notification-duration.zh.md)

## Requirement change

The previous control had a 0.1-second minimum. The new setting accepts zero to suppress temporary bubbles across the desktop. Shortening the duration alone would still show a new bubble for one frame because the desktop checked expiry before insertion.

## Behavior and checks

[Preferences](../../ui/src/preferences.rs) accepts 0 to 5 seconds for editing and loading. The step is 0.1 seconds and the default is 0.5 seconds. [Notifications](../../ui/src/notifications.rs) clears all visible and pending bubbles at zero before painting or requesting an expiry repaint. It counts new history entries so duplicate diagnostics in the same batch stay suppressed. Raising the duration does not replay the backlog. Required confirmations and progress use independent controls.

All three `zero_duration_` [simulations](../../ui/src/notifications/tests.rs) passed. They covered the setting and its serialized value, root and detached viewports, expiry repaint, diagnostic deduplication and re-enabling. No user settings file or native window was opened.
