# A verbatim Windows file path becomes an invalid media reference

English | [中文](e55ae642-7255-46e3-b945-ea93dfdc2bc5-picked-media-disk-prefix.zh.md)

Only the project lost its verbatim drive prefix during relative path calculation. A selected file could become an invalid network-like media reference. Derive the logical spelling from recognized local disk paths on both sides, preserve the selected path, and show a warning for unsupported namespaces or streams.

[`media.rs`](../../ui/src/media.rs) · [`tests.rs`](../../ui/src/media/tests.rs)

The original Mac fixture passed for external files and package members. At `55451fdd`, `picked_verbatim_disk_files_keep_identity_and_reject_non_disk_prefixes` passed on Windows x64. It checked the relative path and the unchanged original selection, and rejected UNC, device and volume paths and alternate data streams. The test used path strings without opening a native file picker.

See also [Trimming an approved folder can select another directory](515a6f53-6724-429d-aa16-bed44ed90d28-media-grant-spelling.md).
