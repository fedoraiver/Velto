# Closing the GUI leaves the port occupied

English | [中文](c8852ae3-6894-48b0-8765-0fcdf217169c-occupied-engine-port.zh.md)

## Symptoms and reproduction

The desktop disappeared but `status` still answered. A second launch failed with a generic startup error. Identify the listener before changing files or stopping anything.

## Cause and fix

The engine and its window have separate lifetimes. Probe loopback with a deadline. A matching build is only a candidate for reopening. The private channel must verify the process, image, project, settings and launch permissions. Reject legacy or foreign listeners.

## Checks and limits

The port fixtures distinguish silent, foreign and mismatched services. In `tools/launcher_session_tests.py`, close the stand-in window and check that a matching reopen keeps the engine PID. A different project or permission set must fail. The stand-in does not exercise a real window.

Source · [Velto-Session.ps1](../../tools/Velto-Session.ps1) · `8d55a91` · `040e50b`

Related cases · [New controls are missing after a successful build](47f0bcc2-5e9f-4880-a914-a6ecbc3b2968-launcher-stale-executables.md)
