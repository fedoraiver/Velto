# The last local reply can be lost when the sender closes

English | [中文](92361ef3-deb7-4144-a076-3f16992d6bce-darwin-channel-eof.zh.md)

On Darwin, resetting the socket receive timeout after peer closure could report invalid input before the client read buffered data or EOF. Poll against the original frame deadline, then receive without blocking. Distinguish a complete final frame from truncation.

[`manager.rs`](../../local/src/manager.rs)

`frame_bounds_cover_short_reads_truncation_and_eof` first returned `InvalidInput` instead of `UnexpectedEof`. The corrected socket-pair test passed. No Manager service ran.

See also [The client gives up during a queued launch](cff84b18-7688-450c-bdaf-7ff6abf27654-manager-queue-deadline.md).
