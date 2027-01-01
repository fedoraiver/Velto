# A CRLF preservation check fails before the edit

English | [中文](06f1c945-d2ef-4c2f-8058-bae9d4625a54-mixed-fixture-endings.zh.md)

## Symptom and cause

The offline instrument regression reported bare LF bytes after undo and redo. Joining declarations with CRLF left LF inside each multiline track string. The input already violated the assertion.

## Correction

[Build the fixture](../../tools/vst2_tests.py) with a single newline convention, normalize once across the complete input and assert the starting bytes. Keep the original byte checks on the saved file. Never normalize the user's source to satisfy this test.

## Regression and limits

The CLI and MCP check passed after correcting the fixture. It exercises offline placement, 16 outputs, history, comments and reopening. No real plug-in was instantiated.
