# A failed VST3 gesture read blocks the editor

English | [中文](9bc36b2f-fd1f-4722-a7fb-45c5b3586251-vst3-pending-gesture.zh.md)

## Symptom and cause

A completed VST3 edit pauses [editor message processing](../../engine/src/plugins/host/native/editor.cpp) until the bridge reads the final parameter value. The [bridge](../../engine/src/plugins/host/native/bridge.cpp) previously cleared the pending flag only on success. If state capture failed and the worker remained healthy, polling could revisit the same gesture, manual save could stay blocked and other editors on the thread could stop responding. The Rust fixture already consumed the notification on failure.

## Correction

Keep the notification pending during verification. [Consume it once](../../engine/src/plugins/host/native/capture.h) when a notified read succeeds or fails. Only a deferred read can leave it pending. Manual capture and checks of the previous state cannot consume another notification. The worker still verifies health and keeps its last confirmed checkpoint on a read failure.

## Verification and limits

Both Windows x64 bridge builds, with and without ARA, passed compilation. The [mock editor test](../../engine/src/plugins/host/native/editor_test.cpp) passed in both configurations. It checks two pending edits, a deferred read, a failed read, a manual retry and the final pending count. The test calls the shared capture logic without a vendor module or a real window. Vendor callbacks and window responsiveness remain unverified.

Related case · [Keeping a failed capture out of project history](d9363b62-98b7-4234-995e-423366eb4a5d-plugin-capture-publication.md)
