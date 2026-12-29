# Editing a plug-in placeholder closes its menu

English | [中文](c02e9516-c9b2-40e5-98a2-7770cb3bfc36-placeholder-menu-closes.zh.md)

## Symptom and cause

Choosing a format dismissed the parent menu before the user could finish entering `class_id`. The VST2 placeholder test exposed the premature close while switching format, rejecting a zero ID and submitting a valid ID.

## Correction

In [devices.rs](../../ui/src/plugins/devices.rs) give the containing menu an explicit outside-click close policy. Keep the draft alive while controls inside the menu change and preserve the explicit submit action.

## Regression and limits

The headless Inspector regression passed after editing the format and completing the placeholder. This checks egui interaction only. No plug-in was opened.
