# The command catalog omits the type of a required input

English | [中文](74e986d1-9a2c-4f71-9a36-f2f3222f46f7-command-input-types.zh.md)

## Reproduction

Run `api::tests::every_schema_dispatches` by exact name. The Windows MIDI and modulation builds and the macOS parameter macro build reached `edit_network.network` with a description but no type. A client reading `describe` could not discover the node, edge, group or device fields. Inspection also found no declared choice between a commit ID and explicit `null` for `set_snapshot_tag.commit`.

## Cause and correction

Both [command fields](../../engine/src/api.rs) hold `serde_json::Value` until the session checks the caller. Deriving the catalog from that storage type loses the input rules. Keep [network revision checks](../../engine/src/session/plugin_history/devices.rs) before parsing the replacement and [tag management checks](../../engine/src/session/versions.rs) before interpreting deletion.

Generate the network schema from the [strict edit types](../../protocol/src/network.rs), including the device type used by the edit reader. In the catalog test, validate a complete removal request with empty node, edge and group arrays. Keep the tag field required and describe both its string and null forms. Omitting the field must never request deletion.

## Verification and limits

Windows x64 and macOS arm64 both built the engine and compiled its tests offline at `566bd9f2`. On each platform, `api::tests::every_schema_dispatches` and `api::tests::catalog_describes_network_edits_and_requires_explicit_tag_deletion` each matched once and passed. The second test checks the self-contained network schema, rejection of unknown fields, both tag values and omission. These checks inspect the catalog and parse requests. They do not run a network edit, change a Git tag or exercise an external client.
