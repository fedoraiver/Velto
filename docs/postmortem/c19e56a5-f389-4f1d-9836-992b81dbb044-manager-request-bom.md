# A byte order mark broke the first Manager request

English | [中文](c19e56a5-f389-4f1d-9836-992b81dbb044-manager-request-bom.zh.md)

## Symptom and cause

On Windows PowerShell 5.1 the .NET Framework standard input writer could emit a console encoding preamble while the process started. Even a caller that wrote UTF-8 bytes directly could then send two unexpected bytes before the first JSON object.

## Fix

[The process helper](../../tools/Velto-Build.ps1) chooses an encoding without a preamble before spawning the child. On the older runtime it restores the caller's console encoding immediately after the start attempt. Write the request as one UTF-8 line, drain both output streams and reject additional replies.

## Verification and limits

[The GUI pipe fixture](../../tools/test_deploy.py) runs a temporary script under `pythonw.exe` with Windows PowerShell and PowerShell 7. It checks a non-ASCII path, encoding restoration, long diagnostics and duplicate replies. Both shells passed the fixture. This isolates the pipe exchange without starting a real project session.
