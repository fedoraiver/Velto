# Clearing plug-in search leaves a one-row picker

English | [中文](a421dba3-2882-44db-8b8d-dd90e681dcba-plugin-picker-height.zh.md)

## Symptoms and reproduction

Open the track instrument or Mixer effect picker with several plug-ins available. Type a search that leaves one match, then clear it. The filter clears, but the list can remain clipped to one row.

## Cause and fix

The outer scroll area sized itself from the previous frame's popup rectangle. A narrow search reduced that rectangle. On clearing the search, the outer clip still limited the inner result list. Size the outer scroll area from the room around the slot. Size the results viewport from the eligible unfiltered entries and cap it at the available height, so filtering no longer changes the picker height.

## Checks and limits

The synthetic input regression opens the instrument and effect pickers below and above their buttons, narrows each list to one and then zero matches, and clears the query. It counts rows inside the clip bounds. The original instrument picker showed 1 of 12 rows after clearing. With the fix, both pickers restored their initial visible rows. Native window behavior remains to be checked.

Source · [picker.rs](../../ui/src/plugins/placement/picker.rs) · [placement tests](../../ui/src/plugins/placement/tests.rs)

Related case · [Double-clicking a device label fails to open its editor](9773a49b-f7ac-48ab-a5a4-5c498ab2f0b3-editor-label-double-click.md)
