# The desktop waited after a plug-in editor was ready

English | [中文](5c887cc1-10dc-41e2-bbab-2a07b7eb6960-editor-launch-polling.zh.md)

## Where the delay came from

Opening an existing editor, adding an instance and loading a plug-in for the first time all involve waiting for replies. The desktop used a fixed 200 ms interval even when a worker finished a step in a few milliseconds. Several waits could accumulate before the desktop knew the window size. Fetching a full device page also rebuilt the preset list. A separate [timeout during native view creation](5d57643b-0145-4279-8e64-e39b873bccb8-slow-plugin-editor.md) can take down a healthy host.

## How the desktop and worker handle startup

The [launch queue](../../ui/src/plugin_launch.rs) checks the worker, editor and client size after 16 ms at the start of each wait. It doubles the interval up to 100 ms while the same step continues. Discovery uses 64 to 200 ms. The [compact editor report](../../engine/src/session/plugin_editor.rs) lets the desktop check progress without fetching presets. The full host report still establishes the running generation. The [wrapper](../../ui/src/wrapper.rs) rechecks client size while waiting for a stream because the first placement can change the size at the current display scale.

For a live start with saved state and no initial checkpoints, the [worker](../../engine/src/plugins/host/ipc.rs) can verify binaries while receiving and checking state. Both checks must succeed before initialization. The worker still verifies restored state by reading it back. During the first 64 ms, [capture](../../engine/src/plugins/host/worker/capture_policy.rs) checks every 4 ms while healthy and waiting for the first publication.

## What the checks measured

On Windows x64, 10 tests selected by `editor_launch` with `--include-ignored` and 67 related tests passed in debug builds. The [virtual clock](../../ui/src/plugin_launch/tests/timing.rs) held each round trip at 8 ms. From queue entry to reported client size, the time fell from 664 to 232 ms for a first load, 440 to 144 ms for an added instance and 224 to 64 ms for a reopen. The clock stopped before the first frame.

The [status benchmark](../../engine/src/session/plugin_editor/binding_tests.rs) measured 1,132 bytes for the device page and 446 bytes for the compact report on the same fixture. In the [startup benchmark](../../engine/src/plugins/host/ipc/tests/launch.rs), two checks on synthetic 1 MiB data took a median of 33.4 ms in sequence and 17.4 ms in parallel over 11 runs each. These benchmarks measure separate operations. CLI and MCP returned identical editor status on an isolated empty project without changing its revision or contents.

The [headless input test](../../ui/src/wrapper/texture/tests/interaction.rs) suppressed a press on the first upload and its unmatched release. The next complete click changed the simulated control and the following texture. Measuring the time from a real click to visible feedback still requires a vendor plug-in, Windows capture and display hardware.
