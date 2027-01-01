# Cached peaks survive a desktop grant change

English | [中文](8bc12ae4-6a9f-4b91-ba33-16704d03db97-waveform-grant-changes.zh.md)

## Symptoms and cause

Removing the desktop's global `files` capability denied new peak reads. The previous waveform could remain visible. Restoring access could also leave an earlier error cached. Neither action changes the project revision or the prepared media generation, the two keys used by [the desktop cache](../../ui/src/arrangement/waveforms.rs).

## Correction

[Managed snapshots](../../engine/src/session/managed.rs) return a null `media_generation` for a desktop without [project-wide file access](../../engine/src/session/participants/local.rs). On the next sync the desktop drops peaks and pending reads. Restoring access supplies the current number again. Bound remote clients still receive the filtered snapshot. Each peak request still checks the current grant.

## Verification and limits

An isolated simulation of the grant and snapshot conditions passed for removal, track restriction, restoration, a replaced connection and a remote actor. The [cache test](../../ui/src/arrangement/waveforms/tests.rs) passed with fake peaks. The simulated socket test `waveform_generation_tracks_desktop_file_access_without_an_edit` in the managed snapshot module still awaited integration testing at the time of this review. A grant change takes effect in the display when the next snapshot arrives.

See also [blank audio clips in Arrangement](4af5fb3e-32d3-460e-9a7c-8d2fdd714b99-blank-clip-waveforms.md).
