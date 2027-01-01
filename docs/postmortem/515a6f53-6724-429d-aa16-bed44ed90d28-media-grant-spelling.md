# Trimming an approved folder can select another directory

English | [中文](515a6f53-6724-429d-aa16-bed44ed90d28-media-grant-spelling.zh.md)

A picker grant ending in a space looked correct in the field, but trimming each line changed the outgoing directory. Preserve every nonempty line and reject picker results containing line breaks before adding them. Never split one choice into multiple approvals.

[`project_open.rs`](../../ui/src/workbench/project_open.rs)

`macos_grants_preserve_spaces_and_reject_multiline_picker_results` verified the painted text and request JSON. The native picker was not opened.
