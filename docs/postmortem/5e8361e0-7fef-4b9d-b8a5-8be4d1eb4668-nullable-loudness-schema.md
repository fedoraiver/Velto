# The export catalog test looked for object constraints on a nullable field

English | [中文](5e8361e0-7fef-4b9d-b8a5-8be4d1eb4668-nullable-loudness-schema.zh.md)

## Trigger and cause

The first run of `api::tests::loudness_catalog_and_requests_keep_settings_on_the_batch_only` failed at `additionalProperties`. Indexing the outer `loudness` schema returned `Null` where the assertion expected `false`. This was a test defect. The request interface did not change.

[ExportLoudness](../../protocol/src/loudness.rs) already uses `anyOf` to require a numeric target or ceiling. [ExportBatch](../../engine/src/api.rs) makes that object optional. With the [locked schema generator](../../Cargo.lock), the outer `anyOf` allows either the object or `null`. The constraints on unknown fields and numeric ranges belong to the object branch.

## Fix and verification

The [catalog regression](../../engine/src/api.rs) checks that omission is allowed, verifies the null branch and selects the object by type. It checks both numeric alternatives and their ranges, then parses requests to verify that the options belong to the batch. This keeps the test independent of branch order.

After the Windows rebuild, the corrected test passed when selected by its exact name. The separate [protocol tests](../../protocol/src/loudness.rs) also passed for valid options, invalid values and temporary storage limits. External client handling of the schema remains unverified.
