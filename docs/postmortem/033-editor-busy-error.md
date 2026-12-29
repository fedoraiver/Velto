# 033 · An editor busy reply is labeled as unsupported

English | [中文](033-editor-busy-error.zh.md)

## Symptoms and reproduction

Request an editor while the previous request is still pending. The old message suggested that the plug-in had no native view.

## Cause and fix

Classify the response code and phase before choosing the hint. Retain the underlying error. Busy asks the user to wait, unsupported offers the parameter page, and a stale response cannot open an editor. Host failures have their own reload guidance.

## Checks and limits

`busy_editor_does_not_imply_an_unsupported_view` compares busy and unsupported responses. The stale-generation tests check that retries cannot target another instance. Vendor-specific diagnostics remain untested.

Source · [plugin_launch.rs](../../ui/src/plugin_launch.rs) · `9903ead`

Related cases · [032](032-missed-worker-failure.md) · [034](034-second-placement-cancels-first.md)
