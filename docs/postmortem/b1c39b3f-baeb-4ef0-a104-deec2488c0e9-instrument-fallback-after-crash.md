# A failed instrument reverts to the built-in sound

English | [中文](b1c39b3f-baeb-4ef0-a104-deec2488c0e9-instrument-fallback-after-crash.zh.md)

## Symptoms and reproduction

When a worker stopped responding the immediate block was silent, but rebuilding the plan could remove the instrument reservation and select the default synth.

## Cause and fix

Retain failed group identity, type and delay separately from the dead worker. Release the mapping and privileges. While the failed record is valid, keep instruments silent and pass dry effects with the recorded delay. Stop, replacement, a slot or bus mismatch, or an external project reload can clear the record. If routing exceeds the delay budget, compensation can fall to zero while instrument silence remains.

## Checks and limits

`retired_instrument_preserves_silence_and_latency_without_a_live_mapping` checks the released mapping, silent track, fallback and compensation in plan metadata. No sample was generated. A failed record must never authorize a new worker.

Source · [tests.rs](../../engine/src/plugins/host/tests.rs) · `ad6fd81`

Related cases · [Repeated plug-in prompts after a desktop trust policy change](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.md) · [A worker crash goes unnoticed with Inspector closed](3c22084d-8299-4287-9946-d58bb4def2d0-missed-worker-failure.md) · [A prepared clip still requires an unavailable processor](34823e9f-d5ea-4637-b4f3-76e0aff74366-unsupported-clip-processing.md)
