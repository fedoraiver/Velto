# 059 · Links break when the source package closes

English | [中文](059-package-link-to-temporary-source.zh.md)

## Symptom and cause

The automatic grant for a direct copy made its temporary `Media/` readable. A link into that folder could pass the collection preview and disappear on normal cleanup.

## Correction

[The collector](../../engine/src/session/collect.rs) rejects temporary canonical link targets. Apply the same rule on repair. To link later, collect a direct copy into persistent storage and open that copy first.

## Regression and limits

The package session regression uses opaque bytes and rejects the second symlink preview. It checks the original bytes after reopening. It does not exercise a third-party media editor.
