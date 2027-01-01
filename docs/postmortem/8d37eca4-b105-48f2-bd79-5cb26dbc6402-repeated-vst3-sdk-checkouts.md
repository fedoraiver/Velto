# T3 repeatedly checks out the VST3 SDK when preparing Velto worktrees

English | [中文](8d37eca4-b105-48f2-bd79-5cb26dbc6402-repeated-vst3-sdk-checkouts.zh.md)

## Symptom and cause

Preparing an independent Velto worktree was slow even before compilation. T3 had discovered the nested Git checkout at `target/vst3sdk` as an additional project repository. Preparing the worktree also checked out SDK content, including about 265 MiB per copy of the `doc` submodule. The bridge used that local path by default, although its [pinned build inputs](../../engine/src/plugins/host/native/CMakeLists.txt) do not require `doc`.

## Correction

Commit `25a09bb` added `target/vst3sdk` to `ignoreRepositories` in [t3.json](../../t3.json). The [per-user installer](../../tools/Install-VeltoVst3Sdk.ps1) reads the SDK and submodule revisions from CMake, fetches only `base`, `cmake`, `pluginterfaces` and `public.sdk` under the pinned SDK, and verifies the revisions, clean checkouts and license before publishing the installation.

In `3045796`, [bridge setup](../../tools/Velto-Bridge.ps1) gives a nonblank `VST3_SDK` priority and otherwise uses `%LOCALAPPDATA%/Velto/SDKs/vst3sdk-3.8.1-build-84`. Worktrees share the SDK sources. Each keeps its own CMake build directory under `target/velto-vst3` and stages the DLL and license for its own destination.

## Verification and limits

An independent T3 worktree created without a manual `repositories` override had no `target/vst3sdk`. The original SDK still had 68 registered worktrees. Check both observations when testing discovery. An explicit repository list can bypass the behavior under test.

The external pinned SDK produced an MSVC x64 bridge that installed successfully. Static inspection verified the license and the three exports required at the time, `velto_vst3_api`, `velto_vst3_abi_6` and `velto_vst3_editor_window_v1`. [Test-SharedBridgeSdk](../../tools/test_velto_bridge.ps1) covers separate build directories and staged installs with simulated inputs. These checks establish neither a worktree creation time bound nor compatibility with a live plug-in.

Related case · [A VST3 device is listed but the host is unavailable](a5f54cb7-36f8-4a4d-b33c-aeb1b3311b4a-missing-vst3-bridge.md)
