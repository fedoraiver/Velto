# 031 · Double-clicking a device label fails to open its editor

English | [中文](031-editor-label-double-click.zh.md)

## Symptoms and reproduction

The Inspector title and some Mixer labels were plain text. A long slot picker could also overlap its own button on the second click in a short viewport.

## Cause and fix

Send the displayed instance through the effective `plugin.open_editor` gesture and the shared revision-bound intent. Keep the picker clear of its anchor. An unbound or remapped gesture must not fall through to a hardcoded double-click.

## Checks and limits

The title, shared instrument, unknown first slot and long-picker tests use synthetic input. Check the emitted instance and absence of a project edit. Focusing an actual vendor window remains unverified.

Source · [picker.rs](../../ui/src/plugins/placement/picker.rs) · `860dad6` · `c0bc86f`

Related cases · [028](028-inspector-instrument-position.md) · [030](030-cold-plugin-catalog.md)
