# Automatic backups keep an idle engine alive

English | [中文](5a2e6d4f-648b-4832-9057-e36beea4007c-backup-resets-idle.zh.md)

## Symptom and cause

The default backup interval and idle threshold are both five minutes. A backup started before the exit check and reset the timer, even when it would find unchanged content.

## Correction

[Separate idle accounting](../../engine/src/session/managed_desktop.rs) from the final busy check. A backup alone delays shutdown without starting another idle period. Continue to protect manual close, sleep and active work.

## Regression and limits

`automatic_backup_blocks_exit_and_sleep_without_resetting_idle_time` checks the predicates with a temporary project. This does not measure a full wall-clock idle cycle.
