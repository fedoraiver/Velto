# A reused session fails equality during background work

English | [中文](02d0373d-d02a-4b85-b327-bde367403ba6-session-reuse-activity.zh.md)

## Symptom and cause

`open_session` and `list_sessions` report live `active` and `idle` flags. A test compared the entire rows across two requests and failed even though the session ID, project, port, process and build still matched.

## Correction

Compare the stable identity fields in `tools/managed_session_tests.py`. Check activity at the point where it controls a decision, such as refusing a close while clients are bound. See `ac8c6d4`.

## Regression and limits

`test_managed_sessions` passed with two temporary projects and separate CLI and MCP bindings. The test does not require a specific schedule for background jobs.
