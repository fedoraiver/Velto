# Links break when the source package closes

English | [中文](fd571e7c-b1f0-4f6a-9094-e4b66bd9fdee-package-link-to-temporary-source.zh.md)

## Symptom and cause

The automatic grant for a direct copy allowed the engine to read the copy's temporary `Media/` folder. A link into that folder could pass the collection preview and disappear on normal cleanup.

## Correction

[The collector](../../engine/src/session/collect.rs) rejects temporary canonical link targets. Apply the same rule on repair. To link later, collect a direct copy into persistent storage and open that copy first.

## Regression and limits

The package session regression first creates a direct copy, then rejects a symlink package preview from that copy. It verifies the external `take.wav` bytes after reopening. Third-party editors remain untested.
