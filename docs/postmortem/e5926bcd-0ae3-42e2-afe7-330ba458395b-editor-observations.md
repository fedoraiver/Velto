# Editor observations could overstate startup work and readiness

English | [中文](e5926bcd-0ae3-42e2-afe7-330ba458395b-editor-observations.zh.md)

## Trigger and symptoms

A manual open that joined an existing background launch could incorrectly include that launch's startup time. A speculative spawn and a cold fallback could also yield two legitimate process records. Uploading a texture did not prove that the desktop would accept input.

## Cause and fix

The [launch queue](../../ui/src/plugin_launch/timeline.rs) tracks which request actually sent the start. The [engine](../../engine/src/session/plugin_editor.rs) associates approval with the opening ticket and worker sequence. The [reader](../../tools/editor_timeline.py) accepts at most two process creations per startup. The [final pass](../../ui/src/wrapper/texture.rs) checks focus, drag state and the unobstructed pointer target. GPU delivery has its own publication sequence, zero CPU mailbox upload bytes and a separate four-byte sample.

## Checks and limits

The [generated traces](../../tools/test_editor_timeline.py) and [headless input tests](../../ui/src/wrapper/texture/tests.rs) check correlation and input eligibility. This metric can include waiting for the pointer. No real launch timing, screen presentation or vendor response was measured.

Eight Python cases passed. Both protocol checks, the background attachment case and both desktop observation tests also passed.
