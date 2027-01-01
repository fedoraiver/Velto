# An ended separation could block a fresh handoff

English | [中文](e987496d-ab10-41d3-8478-f32916952716-ended-separation-review.zh.md)

## Trigger and cause

Reloading prepared media could end a job without changing the project revision. If the desktop then requested import, it kept the obsolete stem list and reopened it from the clip menu. The [panel](../../ui/src/media/separation.rs) cleared results on some failed actions but treated every import error as retryable. A paused review did not poll for invalidation. A reply could also consume whichever request was pending when it arrived.

## Correction

The [session](../../engine/src/session/media/separation.rs) binds each job to the verified connection and grant, working copy, project, revision, active clip UID, region, source declaration, preparation generation and fingerprint. It retires the job on invalidation, including a changed local application setting. Failed preparation releases the job before returning its final status. A missing job returns `separation_ended`. A package conflict with the same valid source permits another attempt.

The desktop [matches each reply](../../ui/src/remote.rs) to a request number that survives resets. It drops old choices on a terminal reply, disconnect or changed preparation generation, even with the window hidden. Reopening requires fresh inspection and consent. See also [stale onset markers after a failed preview](fcffc1b8-fe77-4215-b5e1-b456b4b056ca-stale-onset-markers.md).

## Verification and limits

[Desktop regressions](../../ui/src/media/separation/tests.rs) cover a retryable conflict, denial, failed preparation, reload and late success and error replies. [Session regressions](../../engine/src/session/media/separation/tests.rs) check the connection and metadata generation. The targeted headless and metadata tests passed individually on macOS arm64, including rejection of replies to the previous request while a new inspection was pending. Live UVR6 interaction, device output and real connection loss remain unverified.
