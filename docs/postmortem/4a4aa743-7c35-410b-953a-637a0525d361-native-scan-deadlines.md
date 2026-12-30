# A native scan times out without identifying its last stage

English | [中文](4a4aa743-7c35-410b-953a-637a0525d361-native-scan-deadlines.zh.md)

## Evidence and cause

The reported cache held 249 results. Four entries recorded `Plug-in scanner timed out`. A further 27 were [unsupported VST2 layouts](2efaac68-6c22-4f17-b527-6b6a7f52faff-vst2-layout-identity.md). The other 218 scans succeeded. The old [Windows scanner](../../engine/src/plugins/windows.rs) applied one ten-second deadline and expected a final reply. On timeout or abnormal exit it discarded the partial output. Those four records cannot establish where the child stopped or whether a longer wait would have worked.

## Correction and changed requirements

The child flushes progress before native calls. The parent [decodes bounded frames](../../engine/src/plugins/diagnostics.rs), records the last known stage, measured elapsed time and deadline in milliseconds, and distinguishes timeout, abnormal exit and a returned error. [Cache installation](../../engine/src/plugins/mod.rs) recognizes the old errors without guessing missing measurements.

The new policy gives a scan 30 seconds and an explicitly requested retry of a timeout 60 seconds. Startup and static discovery never launch a retry. [Settings](../../ui/src/plugins/scan.rs) limits batch retries to the visible timeouts and rechecks the pinned targets. Previously, cancelling a batch only stopped subsequent requests. Now `cancel_plugin_scan` requires the initiating connection and the ID from `scan_plugin`. If cancellation wins before the worker commits, it stops the child and preserves the old catalog and cache entry. Continue polling until idle.

## Checks and limits

[Metadata tests](../../engine/src/plugins/tests/scan_reports.rs) cover the reported distribution, incomplete progress, different exits, isolated cache reloads and cancellation racing a commit. [UI tests](../../ui/src/plugins/scan/tests.rs) cover manual cancellation, stale replies and retry selection. Targeted formatting and whitespace checks passed. The integrated engine and UI simulations passed. An initial UI run exposed a clipped manual cancel button. Placing it first on a separate progress row made the control reachable. Native startup, process termination and the four affected modules remain unverified.

See also [Desktop scan permissions](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.md).
