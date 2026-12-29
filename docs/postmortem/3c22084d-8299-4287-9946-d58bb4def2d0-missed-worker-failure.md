# A worker crash goes unnoticed with Inspector closed

English | [中文](3c22084d-8299-4287-9946-d58bb4def2d0-missed-worker-failure.zh.md)

## Symptoms and reproduction

The one-shot open task ended after success. Subsequent fault reporting depended on a panel that could be hidden.

## Cause and fix

Poll host metadata at low frequency outside the panel when enabled devices exist and the queue is idle. Check the response revision. Deduplicate by instance and generation, and give the user a reload path. Observation must not restart a worker.

## Checks and limits

`worker_failures_are_reported_once_per_generation_without_the_inspector` verifies suppression of repeated failure rows and a new notification for the next generation. This simulates failure status without crashing a real worker.

Source · [tests.rs](../../ui/src/plugin_launch/tests.rs) · `9903ead`

Related cases · [A failed instrument reverts to the built-in sound](b1c39b3f-baeb-4ef0-a104-deec2488c0e9-instrument-fallback-after-crash.md) · [An editor busy reply is labeled as unsupported](8425004e-ce1d-4944-ac5a-c48b7f375f2e-editor-busy-error.md)
