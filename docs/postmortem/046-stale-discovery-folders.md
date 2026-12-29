# 046 · Discover uses a different folder list from the one displayed

English | [中文](046-stale-discovery-folders.zh.md)

## Symptom and cause

Another settings writer can replace folder A with B after the desktop loads the list. Checking the version only on save allowed a clean form to search B while still showing A.

## Correction

The [folder form](../../ui/src/plugins/folders.rs) also sends `paths_version` on a clean discovery request. The engine checks it before queuing a search. On conflict, discard or reconcile the draft and read the current rows. Older callers can still omit the token.

## Regression and limits

Check `plugins::folders::tests` in the engine and UI. A stale token must leave `job` empty. The tests use temporary directories and simulated replies. They do not scan installed plug-ins.
