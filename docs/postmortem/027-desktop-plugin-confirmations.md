# 027 · Repeated plug-in prompts after a desktop trust policy change

English | [中文](027-desktop-plugin-confirmations.zh.md)

## Symptoms and reproduction

The user changed the product requirement from per-launch approval to default trust for local desktop actions. A simple `client=gui` condition would let an ordinary connection impersonate that desktop.

## Cause and fix

Match a per-connection challenge to the GUI child through its inherited private channel. Limit prompt-free behavior to the verified desktop's direct operations. Project load, imported bindings and ordinary scripts grant nothing. Automatic state capture and accessibility access remain separate.

## Checks and limits

The child-socket, discovery and editor permission tests passed with simulated identities. Retain negative cases for forged labels and stale generations. This verifies Velto's decision path only. Worker isolation is not a sandbox and cannot dismiss a vendor license dialog.

Source · [plugin_host.rs](../../engine/src/session/plugin_host.rs) · `aadb366` · `f827710`

Related cases · [025](025-instrument-fallback-after-crash.md) · [030](030-cold-plugin-catalog.md)
