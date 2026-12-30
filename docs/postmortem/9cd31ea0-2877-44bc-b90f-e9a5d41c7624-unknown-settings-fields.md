# A retired theme field prevented desktop settings from loading

English | [中文](9cd31ea0-2877-44bc-b90f-e9a5d41c7624-unknown-settings-fields.zh.md)

## Symptom and cause

A settings file containing `desktop.theme.reduced_motion` produced `unknown field reduced_motion` even when the current flag was valid. The [engine](../../engine/src/settings.rs) reads the desktop as JSON and validates selected sections. The [desktop](../../ui/src/preferences.rs) then decoded the entire object using the strict [appearance model](../../ui/src/theme.rs). An extra key in the flattened theme rejected the whole desktop. In sections validated earlier, such as backup settings, an unknown key could stop loading in the engine itself.

## Requirement and fix

The requirement now calls for removing unknown fields from settings objects with a defined set of keys and saving the result. Only `desktop.theme.interface_animations` controls animation. It defaults to `true`. The retired value has no effect. Explicit theme and preset imports remain strict.

The [settings reader](../../protocol/src/settings.rs) uses Serde field names to prune a candidate, including structs inside arrays and maps. Preserve dynamic keys, extension fields, action arguments and explicitly empty bindings. Visit buffered fields separately when a model uses flattening, a tag or a custom decoder. Write the sparse candidate so that default values and UI normalization do not overwrite unrelated choices.

The [engine reader](../../engine/src/settings/cleanup.rs) rejects duplicate keys and invalid values. When the engine can validate the complete candidate it stages the file and rechecks the original contents before replacement. Otherwise the [desktop worker](../../ui/src/preferences/cleanup.rs) validates the synchronized desktop and submits any cleanup through `set_settings` with the original `settings_version`. The worker remembers a failed or unconfirmed attempt across reconnects to avoid repeating it. The [start page](../../ui/src/start_page/local.rs) reads the theme without writing settings.

While desktop validation is pending, another operation can save a language or recent path. Apply only the requested sections to the original document. The regression `settings_cleanup_unrelated_save_does_not_commit_unvalidated_changes` checks that a language change leaves the pending fields on disk when the animation switch has an invalid value.

## Checks and limits

A model simulation using the declared theme fields reproduced the rejected key with and without the current flag. Eight temporary-file cases preserved the current flag or its default, other settings and empty bindings across cleanup and reopen. Three malformed or invalid inputs, a concurrent edit and a simulated write failure retained the original or newer bytes. Targeted Rust formatting and Git whitespace checks passed.

The Rust regressions use the `settings_cleanup_` filter in the protocol, engine and [desktop tests](../../ui/src/preferences/cleanup/tests.rs). Compilation, those tests and the connection wiring await integration verification. The simulation did not exercise Rust deserialization, a native window or a real user configuration.
