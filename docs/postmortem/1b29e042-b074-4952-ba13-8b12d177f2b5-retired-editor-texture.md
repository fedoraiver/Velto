# Pausing before the first texture read could strand a static editor

English | [中文](1b29e042-b074-4952-ba13-8b12d177f2b5-retired-editor-texture.zh.md)

## Trigger and symptoms

Pausing capture could retire an unread GPU texture before any CPU frame existed. A static vendor view might never send another update. A shadowed `current` also broke compilation, and two policy tests were nested under a capture module excluded from test builds.

## Cause and fix

The [reader](../../ui/src/wrapper/texture/gpu.rs) detects retirement without a usable CPU publication. The [client](../../ui/src/wrapper/texture.rs) cancels input and binds a fresh CPU stream, even at the same size. A retained image cannot receive input. The [capture loop](../../engine/src/plugins/host/worker/capture.rs) distinguishes the current frame from the current stream. Both builds import the [texture policy](../../engine/src/plugins/host/worker/texture_policy.rs).

## Checks and limits

The mailbox and [headless UI checks](../../ui/src/wrapper/texture/tests.rs) exercise unread retirement and the replacement frame. The policy checks use synthetic descriptors and deadlines. No adapter, GPU submission, capture session or driver failure was exercised.

The two worker policy tests appeared in the test list and passed. Four mailbox tests and five desktop shared texture tests also passed.
