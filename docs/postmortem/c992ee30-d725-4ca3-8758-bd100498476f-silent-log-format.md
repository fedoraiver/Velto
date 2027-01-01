# The offline report rejects current Mixer logs

English | [中文](c992ee30-d725-4ca3-8758-bd100498476f-silent-log-format.zh.md)

## Symptoms and cause

The [Mixer fixture](../../ui/src/panels/mixer/tests/arranged_cables.rs) added `next_frame_ms` after the click and press intervals. The offline parser and its generated test data both stopped at the press interval. All eight original Python tests passed, yet a fresh Windows capture failed on the first layout. The same parser accepted a truncated success line and an invalid editor opening time.

## Fix and verification

The [log reader](../../tools/silent_measurements.py) checks the complete single-test result, matches the test name throughout and requires all three timings for each of six layouts. It checks the [virtual clock](../../ui/src/plugin_launch/tests/timing.rs) against the start, open and measurement sequence without prescribing exact delays.

A fresh capture of all six supported tests on Windows passed, including 18 Mixer timings. The [offline tests](../../tools/test_silent_baseline.py) reject missing fields, mismatched names, truncated results and inconsistent virtual times. Repeat this check with real test output whenever a producer changes. These fixtures leave native editor interaction and screen presentation unmeasured.

Related fixes include [checking for repeated benchmark captures](0d0cf561-2217-44ab-9cff-b0f7c07b277c-duplicate-benchmark-rounds.md) and [the Mixer layout changes](b0aa9e54-0fe5-4bf0-a1d5-ac19ca047c19-adaptive-mixer-layout.md).
