# The separation catalog needs fields from each action

English | [中文](f7a1072f-7ba2-4a28-b0b0-8acb94ee0a08-separation-action-schema.zh.md)

## Trigger and cause

The first catalog check found the correct tool and decoded a hand-written status request. It missed a problem with requests built from the published schema. The [command](../../engine/src/api.rs) uses `op` and its [request](../../protocol/src/separation.rs) uses a second discriminator, `action`. Removing `op` leaves the action-specific requirements inside `oneOf`. A caller using only the outer required fields could send an empty object. A closed outer object without declarations for the branch fields also rejects valid inputs. The first targeted test exposed a second consequence of nesting. The generated branches omitted `additionalProperties`, so declaring all possible keys on the outer object alone allowed fields from the wrong action.

## Correction

Build the separation tool's outer properties from its eight branches. Require `action` and list its permitted values. After removing the operation tag, set `additionalProperties` to `false` on each branch and keep its required fields. This prevents one action from accepting another action's fields. The minimal catalog example uses `status` with a `job`. The desktop permission check still applies on dispatch. See also [an ended separation blocking a new handoff](e987496d-ab10-41d3-8478-f32916952716-ended-separation-review.md).

## Verification and limits

The [schema regression](../../engine/src/api.rs) checks the outer fields and each branch against a minimal JSON request. It also checks missing required fields and fields borrowed from another action. The [authorization regression](../../engine/src/session/media/separation/tests.rs) checks nested and unverified requests. The first run passed the authorization check and failed the branch check. Both tests passed individually on macOS arm64 after the correction. The complete catalog across modules, external validators and live handoffs remain unverified here.
