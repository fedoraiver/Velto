# Repeated plug-in prompts after a desktop trust policy change

English | [中文](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.zh.md)

## Symptoms and reproduction

The user changed the product requirement from per-launch approval to default trust for local desktop actions. A simple `client=gui` condition would let an ordinary connection impersonate that desktop.

## Cause and fix

Match a per-connection challenge to the GUI child through its inherited private channel. Limit prompt-free behavior to the verified desktop's direct operations. Project load, imported bindings and ordinary scripts grant nothing. Automatic state capture and accessibility access remain separate.

## Checks and limits

The child-socket, discovery and editor permission tests passed with simulated identities. Retain negative cases for forged labels and stale generations. This verifies Velto's decision path only. Worker isolation is not a sandbox and cannot dismiss a vendor license dialog.

Source · [plugin_host.rs](../../engine/src/session/plugin_host.rs) · `aadb366` · `f827710`

Related cases · [A failed instrument reverts to the built-in sound](b1c39b3f-baeb-4ef0-a104-deec2488c0e9-instrument-fallback-after-crash.md) · [A saved device cannot open after engine restart](2bbec8a1-febd-446f-932c-be801161fbbb-cold-plugin-catalog.md)

## Requirement change for local approval on Windows x64

An eligible local caller can now ask the user to remember a verified native module. The [trust store](../../engine/src/plugins/trust.rs) binds this choice to the settings scope and exact binary identity. Only a direct verified desktop can list or revoke records. Managed sessions also require global plug-in and file access. Nested actions, scripts, offline requests and remote participants inherit no remembered approval.

The [dispatch checks](../../engine/src/session/plugin_editor/events/tests.rs) use a simulated desktop. The [store tests](../../engine/src/plugins/trust/tests.rs) use temporary records. Native prompts and real account storage remain unverified. See [cancellation during ARA launch](9fed7934-9834-475b-b854-aba404a546fc-ara-trust-cancellation.md).

The [trust panel regression](../../ui/src/preferences/plugin_trust.rs) initially hit the [headless texture disposal assertion](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md). The fixture clears unused deltas before checking the displayed path, original value and record ID in the revocation request.

The isolated list and revoke dispatch, managed access, seven store tests and simulated panel click all passed. No operating system grant was created.
