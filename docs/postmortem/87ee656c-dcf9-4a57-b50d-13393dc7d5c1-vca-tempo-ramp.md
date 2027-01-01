# A midpoint check missed VCA errors during tempo ramps

English | [中文](87ee656c-dcf9-4a57-b50d-13393dc7d5c1-vca-tempo-ramp.zh.md)

## Trigger and cause

With simultaneous tempo and gain ramps, beat-to-frame conversion and dB-to-linear conversion can curve in opposite directions. A straight line between two gain values may match the midpoint yet miss both quarter points. A midpoint-only test accepted the entire interval.

## Correction

[The VCA lane compiler](../../engine/src/audio/vca.rs) checks relative error at one quarter, one half and three quarters. It subdivides if any check exceeds 0.00005. The existing limit on control points still applies. Members share the prepared lane, so the callback still performs a lookup and linear interpolation.

## Verification

[The tempo and gain regression](../../engine/src/audio/vca/tests.rs) chooses a tempo ratio that makes the midpoint agree while gain falls from unity to one quarter. It compares all three positions with the beat-domain reference. This check compiled the test without running it. Numerical agreement during playback and export remains unverified.

The Windows test build succeeded and listed `vca_tempo_and_gain_ramps_can_agree_only_at_the_midpoint`. No sample or gain processing ran.
