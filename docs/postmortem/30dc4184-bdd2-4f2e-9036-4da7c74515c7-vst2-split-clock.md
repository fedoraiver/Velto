# Automation splits shift the reported musical position

English | [中文](30dc4184-bdd2-4f2e-9036-4da7c74515c7-vst2-split-clock.zh.md)

## Symptom and cause

A plug-in can ask for the clock at each automation boundary. Advancing beats from the block's initial tempo gives the wrong position on a tempo ramp. Latency can also put two processors in different bars.

## Correction

The control thread prepares timing ramps. Each submission selects the map interval for its input latency. [time.rs](../../engine/src/plugins/host/vst2/time.rs) derives PPQ, tempo and bar start from the absolute frame. Keep the stopped clock fixed. The original fix required updating both ends of worker protocol 11 together. See [the later protocol change](2e217b91-7944-4692-ad78-c560963d9055-note-layout-version.md).

## Regression and limits

`automation_split_clocks_match_absolute_project_frames` and `stopped_clock_is_pinned_and_invalid_split_metadata_is_rejected` compare metadata across boundaries. They passed without processing audio. Native synchronization remains unverified.
