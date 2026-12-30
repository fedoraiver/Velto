# Use track names for frozen audio

English | [中文](34475dd9-dccf-426a-8dcd-58a2bf160ea9-freeze-display-names.zh.md)

## Requirement change

A frozen clip showed a long `frozen_` token. [Freeze preparation](../../engine/src/exports/consolidate.rs) uses the same nonce for the media ID and protected file. The desktop displayed that ID as a label. Renaming the package member would also change the identity used to reopen and thaw the track.

## Display and export

[FreezeNames](../../ui/src/arrangement/freeze_names.rs) checks the retained placements, single active media clip and matching ID and path. It derives a localized label from the current track and numbers repeated labels in project order. Copied tracks can use different labels for the same source. The source list uses the first matching track. [Exports](../../ui/src/exports.rs) keeps a user-edited stem filename. A generated suggestion for a separate export can change without touching the protected WAV.

## Verification

All six `freeze_names` simulations passed. They cover clip labels, rename and reopen, copied tracks, misleading prefixes, original preparation requests, queue results and custom filenames. They use synthetic documents and export jobs. No audio was frozen, exported or thawed.
