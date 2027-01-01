# Deleting a track could leave parts of its labels as comments

English | [中文](1e965ab9-0fe6-40fb-aead-7fa92a31e0e0-track-deletion-quoted-slashes.zh.md)

## Trigger and cause

Delete a track whose [version name](../../engine/src/format/track_versions.rs) or [key annotation](../../engine/src/format/key_map.rs) contains `//`. The [deletion loop](../../engine/src/edit.rs) skipped quoted text only in the track header. On later rows it retained everything from the first pair of slashes, leaving part of the deleted label in the project.

## Fix

Use the existing `code` scanner on every row in the deleted block. It skips escaped quotes and slashes inside strings. Retain only actual comments and their original line endings.

## Verification and limits

Static review confirmed that both quoted fields can contain slashes. The [text regression](../../engine/src/edit.rs) `deleting_track_retains_only_unquoted_comments` compares the complete CRLF document after deletion and parses the result. It covers escaped quotes, adjacent and standalone comments, and an untouched second track. This regression passed on Apple silicon at `c00a5762`. Full session undo remains unverified.
