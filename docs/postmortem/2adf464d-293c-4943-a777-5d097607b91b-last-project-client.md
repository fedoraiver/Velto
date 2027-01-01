# The project engine stayed open after the last editor left

English | [中文](2adf464d-293c-4943-a777-5d097607b91b-last-project-client.zh.md)

## Symptom and cause

After the project window closed, deployment could not replace `target/use/velto-engine.exe`. The report described a surviving engine and its plug-in workers. A build can succeed while a process still owns the installed executable. We did not inspect the user's running processes or try to replace the file.

The [managed session](../../engine/src/session/managed.rs) waited 300 seconds after becoming idle. [Work checks](../../engine/src/session/managed_desktop.rs) counted every live plug-in group as busy, because an editor can change state without sending a gesture. An unchanged group could therefore keep its engine alive indefinitely. Reducing the timeout alone would leave that blocker in place.

The first fix required every group to agree before any worker could stop. A single refusal could therefore keep unrelated workers running. The [recovery checks](../../engine/src/plugins/host/idle.rs) still keep the engine available if a failed group has no verified saved state or a distinct startup checkpoint exists only in memory.

## Revised lifetime and protections

The user asked for immediate cleanup after a normal project close. The participant count alone cannot authorize it. It excludes the desktop, and a broken transport can leave a perfectly usable editor running.

1. The [private desktop channel](../../engine/src/session/plugin_editor/bindings.rs) records successful process exit separately for each launch. A new desktop replaces the old receipt. While the pipe, child or another authorized participant remains, the session stays available. Headless CLI calls keep the original idle period. An abnormal desktop exit does not enable immediate cleanup.
2. The [control loop](../../engine/src/main.rs) drains queued disconnects. [Request admission](../../engine/src/admission.rs) covers each received message through the socket reply. A final check cannot run in the middle of a bind or a pending response. The control thread never waits for a reader that needs its queue drained.
3. Active work, backups, pending editor actions, unretained edits, a changed checkout or an unrecoverable kept draft prevent cleanup. A failed check is rate-limited. The first check after the last participant or blocking job leaves has no idle delay. [Session checks](../../engine/src/session/plugin_host.rs) allow output to drain and verify that saved state is readable before detaching an idle stream.
4. Before closing, the desktop calls `check_plugin_exit` to identify the blocking instance and stage when available. This read-only check cannot save changes or stop a worker. Once the last client leaves, [worker IPC](../../engine/src/plugins/host/ipc/idle.rs) uses `PrepareRelease` to check each group afresh. Two live readbacks must agree with each other and with the saved state or a verified initial checkpoint. A pending gesture, new focus-loss event, failed automatic save or missing evidence blocks that group. Other verified groups can stop independently.
5. After `Stop`, retiring workers leave the usable group list. The engine waits for confirmed exit, including slow shutdowns. Other projects, the shared Manager and standalone engines keep their lifetimes. Explicit close, sleep and discard retain separate safeguards.

## Verification

[Last-client tests](../../engine/src/session/managed/last_client_tests.rs) exercise temporary packages, simulated desktop pipes, concurrent identities, disconnect order, delayed work, retained undo history, unknown edits and silent worker processes. [Worker tests](../../engine/src/plugins/host/ipc/idle/tests.rs) check multi-group refusal, unchanged state, pending input and isolation during retirement. The test executable supplies metadata in place of a native loader and omits the processing thread.

The first joint run found seven failures. The [test transport](../../engine/src/plugins/host/ipc.rs) closed the worker's output pipe on `Stop` before the Rust test harness could write its summary. A minimal child reproduced Windows error 232 and exit code 101. Draining the test output through EOF restored exit code 0. The production check still requires successful termination.

The integrated Windows x64 build passed. All 10 last-client cases, 6 `idle_release_` cases, 4 `managed_exit_` cases, 7 managed desktop checks and 2 admission tests passed in both parallel and serial runs. Temporary test directories were isolated from user data.

On Windows x64 at `b18e3b20`, all 12 `idle_release_` tests, 11 `last_client_tests` and 4 [headless desktop tests](../../ui/src/titlebar/close/tests.rs) matching `plugin_exit_` passed without skips. These checks covered independent group release, slow shutdown, late replies after reconnection and read-only retries.

The reported deployment lock, Windows process timing, real plug-in state capture and slow vendor destructors remain unverified. Do not force-stop a session to clear a deployment lock. Reopen the existing project to inspect pending changes. See also [periodic backups and idle time](5a2e6d4f-648b-4832-9057-e36beea4007c-backup-resets-idle.md).

## Compilation in the benchmark example

The [benchmark example](../../engine/examples/benchmark.rs) nests engine modules under a separate module. Two absolute visibility paths in [idle release](../../engine/src/plugins/host/ipc/idle.rs) failed to resolve there. Relative paths now restrict both methods to the same enclosing host module in either crate. The example compiled alongside the filtered engine tests. No benchmark or plug-in ran for this check.
