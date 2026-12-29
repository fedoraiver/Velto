# Discover uses a different folder list from the one displayed

English | [中文](4414a9d2-4f4b-451f-813b-470ad1970a0a-stale-discovery-folders.zh.md)

## Symptom and cause

Another settings writer can replace folder A with B after the desktop loads the list. Checking the version only on save allowed a clean form to search B while still showing A.

## Correction

The [folder form](../../ui/src/plugins/folders.rs) sends `paths_version` even for an unchanged list. The engine checks it before queuing a search. On conflict, discard edits and reload, then reapply needed edits manually. Older callers may omit the token.

## Regression and limits

Check `plugins::folders::tests` in the engine and UI. A stale token must leave `job` empty. The tests use temporary directories and simulated replies. They do not scan installed plug-ins.
