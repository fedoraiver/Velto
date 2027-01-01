# A cancelled external editor could enter the hidden CLAP cache

English | [中文](cf01d865-0e61-44b8-a158-60c3602973f1-editor-cancellation.zh.md)

## Trigger and symptoms

The separate window could finish opening after cancellation or loss of authority. Normal close can hide a reusable view. Routing a late result through that path could keep a cancelled view alive. A generation alone also matches a later open on the same running instance.

## Cause and fix

The [request owner](../../engine/src/session/plugin_editor.rs) checks connection, instance, generation, ticket type and value. An `external_ticket` carries no authority. Accepted placement ends the ticket, including a separate window placement. Cancellation drains an in-flight constructor and sends [destruction](../../engine/src/plugins/host/worker/rack.rs) for a live result. Ordinary close keeps the [CLAP reuse policy](../../engine/src/plugins/host/clap/reuse.rs).

## Checks and limits

The [request tests](../../engine/src/session/plugin_editor/tests.rs) cover wrong owners, kinds and generations, cancellation during approval and construction, and reopening in the same generation. Vendor window lifetime remains unverified. See also [desktop reconnection](f3b05d9d-e0fd-413d-9449-5d5b82f01211-editor-reconnect.md).

Both external ticket cases, four embedded ticket cases and seven reuse policy checks passed with simulated state.
