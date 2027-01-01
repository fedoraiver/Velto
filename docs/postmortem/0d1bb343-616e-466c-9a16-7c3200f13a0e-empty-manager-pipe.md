# Listing sessions fails with unexpected end of file

English | [中文](0d1bb343-616e-466c-9a16-7c3200f13a0e-empty-manager-pipe.zh.md)

## Symptom and cause

`list_sessions` failed with `manager_io` before the client opened a project. Even with the manager already listening, the client failed before reading its greeting. A connected Windows byte pipe in `PIPE_NOWAIT` mode can complete an empty read while the other end prepares a frame.

## Correction

In [pipe.rs](../../manager/src/manager/pipe.rs), probe the pipe with `PeekNamedPipe` after a zero-length read. Preserve queued bytes. Wait within the original deadline when still connected and empty. Propagate a disconnected pipe error. Keep peer, build and frame checks and send each request only once.

## Regression and limits

A private Windows pipe probe failed with `UnexpectedEof` before the fix and completed the greeting, request, response and acknowledgement afterwards. `connected_empty_pipe_waits_for_delayed_frames_in_both_directions` also checks closure. The probe used no user session or audio device.
