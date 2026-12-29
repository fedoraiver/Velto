# Undo cannot recover a package after an external media substitution

English | [中文](280dc694-6a30-480e-8ecc-56af2ec51efb-package-media-history.zh.md)

## Symptom and cause

A source edit can introduce a path that the container cannot represent. Undo restores the text but the resource pool retains the other path as a historical version.

## Correction

Check the [package inventory](../../engine/src/session/managed.rs) before staging a resource version and during transaction preview. `relink_media_link` only repairs an existing manifest entry with matching length and fingerprint. For a copied package or different bytes, work on a direct folder copy.

## Regression and limits

`package_session_guards_private_files_and_reopens_without_external_media` compares the revision and pool stamp after rejection, then saves a title change. No decoder or input stream is involved.
