# 056 · Editing a plug-in placeholder closes its menu

English | [中文](056-placeholder-menu-closes.zh.md)

## Symptom and cause

The role or format choice dismissed the parent menu before the remaining class and identity fields could be completed. Adding VST2 exposed the problem in the multi-step placeholder test.

## Correction

In [devices.rs](../../ui/src/plugins/devices.rs) give the containing menu an explicit outside-click close policy. Keep the draft alive while controls inside the menu change and preserve the explicit submit action.

## Regression and limits

The headless Inspector regression passed after editing the format and completing the placeholder. This checks egui interaction only. No plug-in was opened.
