# Rounding at a clip edge rejects a peak page

English | [中文](672e04c2-db21-402a-98ed-a1074002f642-waveform-cut-roundoff.zh.md)

## Symptoms and cause

A request covering a whole placement could fail even though scrolling inside the clip worked. A decimal boundary such as `0.3` can fall just outside the computed start `0.1 + 0.2`. [Page validation](../../protocol/src/media/peaks.rs) compared the bounds strictly before [placement timing](../../engine/src/session/time_map.rs) could recognize the same beat.

## Correction

Before validating a [peak request](../../engine/src/session/media/peaks.rs), move an outward rounding difference back to the exact cut only when [BeatRange::same_beat](../../protocol/src/lib.rs) agrees. The response reports the corrected bounds. Negative starts, real overruns and empty ranges remain invalid.

## Verification and limits

An isolated check of the range logic rejected the decimal start before the change. Afterward it accepted both rounded edges, returned all 32 requested columns and rejected larger overruns on either side. The regression is `waveform_edges_accept_decimal_roundoff_but_reject_crossing_a_cut`. No audio data or network transport was used. The user's original clip coordinates remain unknown.

See also [blank audio clips in Arrangement](4af5fb3e-32d3-460e-9a7c-8d2fdd714b99-blank-clip-waveforms.md).
