# 052 · Automation splits shift the reported musical position

English | [中文](052-vst2-split-clock.zh.md)

## Symptom and cause

A plug-in can ask for the clock at each automation boundary. Advancing beats from the block’s initial tempo gives the wrong position on a tempo ramp. Latency can also put two processors in different bars.

## Correction

In [time.rs](../../engine/src/plugins/host/vst2/time.rs), derive PPQ, tempo and bar start from the absolute frame. The control thread supplies bounded map segments for each input latency. Keep the stopped clock fixed. Update both ends of worker protocol 11 together.

## Regression and limits

`automation_split_clocks_match_absolute_project_frames` and `stopped_clock_is_pinned_and_invalid_split_metadata_is_rejected` compare metadata across boundaries. They passed without processing audio. Native synchronization remains unverified.
