# Onset detection had no authorized client route

English | [中文](97cc072d-ee7a-4768-8381-4f9d476e64a1-onset-query-dispatch.zh.md)

## Trigger and cause

Integration review found a [page reader](../../engine/src/session/media/transients.rs) and an Arrangement menu, but no `read_media_transients` entry in the command catalog. The desktop defined a reply event without a matching handler. A client could neither discover the operation nor finish a review. Registering only the command would still leave script and managed access undefined.

## Correction

The [command](../../engine/src/api.rs) and [session dispatch](../../engine/src/session.rs) take the same typed query as the [script reader](../../engine/src/automation/events.rs). The [managed desktop check](../../engine/src/session/participants/local.rs) requires global `files` on every page. The script context exposes the prepared generation only with `project.read`, `media.read` and `files.read`. The [registered action](../../engine/src/automation/registry.rs) adds `actions.invoke` and has no undo step. The [desktop](../../ui/src/main.rs) requests and consumes pages through its own event.

## Verification and limits

The [script grant matrix](../../engine/src/automation/media_tests.rs), [managed access checks](../../engine/src/session/participants/tests.rs) and [stale and unprepared requests](../../engine/src/session/media/transients/tests.rs) passed individually with metadata only. They checked the catalog, each missing permission, track scope, action restrictions and rejection before source analysis. They exercised no external clients, script worker, media decoding or prepared audio. See [stale onset markers](fcffc1b8-fe77-4215-b5e1-b456b4b056ca-stale-onset-markers.md) for the lifetime of results after a grant change.
