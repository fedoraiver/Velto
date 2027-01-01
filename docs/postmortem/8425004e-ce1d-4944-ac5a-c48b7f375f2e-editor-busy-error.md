# An editor busy reply is labeled as unsupported

English | [中文](8425004e-ce1d-4944-ac5a-c48b7f375f2e-editor-busy-error.zh.md)

## Symptoms and reproduction

Request an editor while the previous request is still pending. The old message suggested that the plug-in had no native view.

## Cause and fix

Classify the response code and phase before choosing the hint. Retain the underlying error. For a busy editor, ask the user to wait. For an unsupported view, offer the parameter page. A stale response cannot open an editor. Host failures have their own reload guidance.

## Checks and limits

`busy_editor_does_not_imply_an_unsupported_view` compares busy and unsupported responses. The stale-generation tests check that retries cannot target another instance. Vendor-specific diagnostics remain untested.

Source · [plugin_launch.rs](../../ui/src/plugin_launch.rs) · `9903ead`

Related cases · [A worker crash goes unnoticed with Inspector closed](3c22084d-8299-4287-9946-d58bb4def2d0-missed-worker-failure.md) · [Adding B cancels the pending editor for A](779f680f-605c-40d8-9bfa-1766abf6a37a-second-placement-cancels-first.md)
