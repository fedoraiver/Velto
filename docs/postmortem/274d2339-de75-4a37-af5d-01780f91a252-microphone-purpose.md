# The standalone engine cannot request microphone access

English | [中文](274d2339-de75-4a37-af5d-01780f91a252-microphone-purpose.zh.md)

The permission check reads the main bundle of the requesting process. If only the app supplies a purpose description, a directly launched engine lacks one. Embed the description in the engine's Mach-O image and ship English and Simplified Chinese app strings. Consent completion clears the pending request. It never arms an input.

[`Info.plist`](../../engine/macos/Info.plist) · [`microphone.rs`](../../engine/src/audio/capture/microphone.rs) · [`package_macos.py`](../../tools/package_macos.py)

`coreaudio_never_prompts_for_restricted_denied_unknown_or_missing_purpose` and the local bundle's `--verify` passed. The system prompt and real recording remain untested.
