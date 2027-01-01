# Windows relink fixtures wrote device paths into media manifests

English | [中文](2e0024d9-ebfe-4cf9-b8b1-25ffb3f3cda7-relink-manifest-paths.zh.md)

## Trigger and cause

At `5b03d307`, `batch_relink_protects_inactive_ara_aliases_and_expires_on_version_switch` passed on macOS. On Windows, `relink_inputs` rejected the fixture with `Invalid .velto-links.json media manifest.` before the test could check the inactive placement.

The [relink tests](../../engine/src/session/media/relink/tests.rs) canonicalized the temporary directory. On Windows this added a verbatim path prefix. Two fixtures copied that spelling directly into `File.source`. The [manifest validator](../../engine/src/package/links.rs) calls [validate_path](../../engine/src/media.rs), which rejects device prefixes. The [collector](../../engine/src/session/collect.rs) already converts canonical paths before writing the manifest.

## Correction and checks

Use [absolute_name](../../engine/src/session/collect/links.rs) for both the shared link and the collision fixture. Validate the shared manifest before writing it. Keep its original indentation so undo still has to restore the exact bytes.

Run the inactive alias test, `batch_relink_protects_all_aliases_of_an_ara_bound_link` and `batch_relink_second_link_collision_rolls_back_the_entire_batch` on both platforms. Check that the inactive binding protects both aliases, switching versions expires the preview and a competing file survives rollback. These checks use disposable directories and inert markers. They do not exercise a live ARA plug-in or playback. See [track version focus in repair history](f9a8e406-256e-4e07-a44d-d1d43312cadf-relink-version-focus.md).
