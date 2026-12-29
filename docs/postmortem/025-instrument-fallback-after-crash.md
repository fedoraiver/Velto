# 025 · A failed instrument reverts to the built-in sound

English | [中文](025-instrument-fallback-after-crash.zh.md)

## Symptoms and reproduction

When a worker stopped responding the immediate block was silent, but rebuilding the plan could remove the instrument reservation and select the default synth.

## Cause and fix

Retain failed group identity, type and delay separately from the dead worker. Release the mapping and privileges. While the failed record is valid, keep instruments silent and pass dry effects with the recorded delay. Stop, replacement, a slot or bus mismatch, or an external project reload can clear the record. If routing exceeds the delay budget, compensation can fall to zero while instrument silence remains.

## Checks and limits

`retired_instrument_preserves_silence_and_latency_without_a_live_mapping` checks the released mapping, silent track, fallback and compensation in plan metadata. No sample was generated. A failed record must never authorize a new worker.

Source · [tests.rs](../../engine/src/plugins/host/tests.rs) · `ad6fd81`

Related cases · [027](027-desktop-plugin-confirmations.md) · [032](032-missed-worker-failure.md) · [035](035-unsupported-clip-processing.md)
