# Temporary package cleanup fails with Windows error 32

English | [中文](b2cf72d8-d789-427c-9890-9489aac8ca06-workspace-close-race.zh.md)

## Symptom and cause

The close request succeeded and discovery stopped listing the engine. The test immediately removed the temporary package tree while the retiring process still held the workspace directory.

## Correction

In `tools/managed_session_tests.py`, verify the session ID and project path, open a synchronization handle before requesting close, then wait for that process to exit. Keep the wait bounded and always release the handle. See `ac8c6d4`.

## Regression and limits

`test_portable_copy_opens_under_its_outer_identity` passed with temporary projects after this change. The check covers normal headless shutdown. It does not cover a forced exit or an open desktop.
