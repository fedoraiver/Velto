# A VST3 device is listed but the host is unavailable

English | [中文](a5f54cb7-36f8-4a4d-b33c-aeb1b3311b4a-missing-vst3-bridge.zh.md)

## Symptoms and reproduction

An installed class could be selected and saved, yet Start and Open were disabled. Inspect `formats.vst3` and `format_diagnostics.vst3` for the actual engine directory. CLAP can make `available` true independently.

## Cause and fix

Discovery reads metadata. On Windows x64, execution also needs the matching DLL beside the engine. Build or verify the bridge and license together, check the machine type and ABI exports, and refresh status after repair. Never copy the newest DLL found in a different worktree.

## Checks and limits

The SDK bridge compiled. Static export inspection, a repeated build and synthetic missing or wrong bridge cases passed. No DLL was loaded. These checks cannot establish compatibility with Hammond B-3X or any other vendor plug-in.

Source · [Velto-Bridge.ps1](../../tools/Velto-Bridge.ps1) · `cb2c8cd` · `e1e4b42` · `1ca1e37`

Related cases · [New controls are missing after a successful build](47f0bcc2-5e9f-4880-a914-a6ecbc3b2968-launcher-stale-executables.md)
