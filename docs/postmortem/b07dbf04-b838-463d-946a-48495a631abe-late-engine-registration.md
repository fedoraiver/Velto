# A late startup retains an unregistered project lock

English | [中文](b07dbf04-b838-463d-946a-48495a631abe-late-engine-registration.zh.md)

## Symptom and cause

Dropping a child handle after the readiness deadline leaves the child running. A late reply could leave a writer invisible to session discovery.

## Correction

[Transfer ownership](../../manager/src/manager/engine.rs) only after validating the readiness message. On failure, verify the handle of the just-launched child before bounded cleanup. Do not apply this to an existing registered engine.

## Regression and limits

`timeout_cancels_pending_startup_before_a_late_reply` and `queued_ready_reply_transfers_ownership_even_at_the_deadline` use synthetic messages. No live user process was interrupted.
