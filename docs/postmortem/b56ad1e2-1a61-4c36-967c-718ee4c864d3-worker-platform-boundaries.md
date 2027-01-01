# A shared editor path pulled in platform-specific worker code

English | [中文](b56ad1e2-1a61-4c36-967c-718ee4c864d3-worker-platform-boundaries.zh.md)

## Trigger and cause

The Windows branch added process prewarming, file pins, hidden CLAP views and shared textures inside modules that previously ran only on Windows. The Apple silicon branch compiled the same modules for Cocoa. The automatic merge left the [DX12 reader](../../ui/src/wrapper/texture/gpu.rs) and [D3D11 policy](../../engine/src/plugins/host/worker/texture_policy.rs) reachable on macOS. Adding Windows dependencies there would still leave a process created before the Mac parent could pass its mapping and read-only ARA descriptor.

## Fix

Choose the startup sequence for each platform before allocating worker resources. [Windows](../../engine/src/plugins/host/ipc/prewarm.rs) can prepare an empty child, then recheck approval before startup. The [Mac spawn path](../../engine/src/plugins/host/ipc.rs) installs the mapping and any document grant before creating the child. The [Mac image pins](../../engine/src/plugins/host/worker/binaries_macos.rs) resolve the bundle and its executable again around loading. Windows keeps its [loader identity checks](../../engine/src/plugins/host/worker/binaries.rs).

Keep the [CPU image path](../../ui/src/wrapper/texture.rs) on both platforms and compile the GPU handoff only on Windows. A [Cocoa close](../../engine/src/plugins/host/worker/cocoa_placement.rs) destroys the view. A later open still needs a separate local decision, including after reconnection. The [note layout check](2e217b91-7944-4692-ad78-c560963d9055-note-layout-version.md) applies to both platforms. It cannot establish [Cocoa editor support](d333842f-beb0-401f-a44c-99a427a2ab13-macos-editor-capability.md).

## Verification and limits

Static inspection confirmed the platform conditions, the descriptor handoff order and both paths through the shared rack. Check the engine, UI and protocol with locked offline test compilation and a normal build on each platform. The test rack omits the native loader. Compiling it alone misses production-only imports. This inspection did not run a worker, open a view, load a bridge or verify hardware.

The first Apple silicon test compilation of the merge exposed four more mismatched conditions. The [MPE encoder](../../engine/src/plugins/host/shared.rs) was visible to tests but missing from production CLAP and VST2. [State restoration](../../engine/src/plugins/host/clap/state.rs) tried to discard a hidden Cocoa view, and two [approval fixtures](../../engine/src/plugins/host/ipc/tests.rs) initialized a Windows-only prewarm field. The [launch validation closure](../../engine/src/plugins/host/mod.rs) inferred its error type only from the Windows call. Compile the encoder for both workers, keep hidden-view cleanup and prewarming on Windows and declare the shared error type explicitly.

After these fixes, the engine, UI and protocol passed both locked offline test compilation and a normal build on Apple silicon. All 69 individually selected unit tests passed. They included the [ABI header and export checks](../../engine/src/plugins/host/bridge.rs), [IPC rejection of the previous note layout](../../engine/src/plugins/host/ipc/tests.rs) and [CLAP note expression conversion](../../engine/src/plugins/host/clap/tests.rs). These checks use synthetic data. They leave Windows prewarming, native loading and Cocoa interaction unverified.
