# Switching tabs could exhaust the editor frame budget

English | [中文](1c6cbf2f-7158-40d2-92ac-18bc1142a682-editor-frame-budget.zh.md)

## Trigger and cause

Keep three 4096 × 4096 editor streams visible and switch the fourth from tab `z` to tab `a`. Each BGRA frame occupies 64 MiB. Four frames fit the 256 MiB desktop budget. The [Wrapper](../../ui/src/wrapper.rs) used to process views one at a time in instance ID order. It requested a fifth slot for `a` before releasing the slot for `z`. Allocation failed, so the Wrapper switched to separate-window mode.

The [mailbox](../../local/src/editor.rs) also used to open the mapping before reserving the desktop bytes. Even an over-budget request could temporarily allocate another mapping.

## Correction

Retire obsolete streams for all views after layout, then allocate replacements. Keep unaffected streams and their input state. Reserve the pixel bytes before opening a mapping. A failed open or view creation returns only its own reservation. Unmap the desktop view and close its handle before returning the bytes. A worker may still hold a reference. See [editor stream lifetime](6f054e3e-03e3-45be-9cc9-ac23a3ea7859-editor-stream-lifetime.md).

## Verification and limits

On Windows x64 the [tab switch test](../../ui/src/wrapper/texture/lifetimes.rs) failed when switching to `a` before the fix and passed in both directions afterward. Run the full-budget test alone because parallel tests use the same process-wide quota.

```powershell
cargo test --locked -p velto-ui --bin velto-gui -- wrapper::texture::lifetimes::texture_lifetime_full_budget_tab_switch_is_independent_of_id_order --exact --ignored
```

The small-frame test alternates between two tabs over 64 layout passes and verifies that the other three stream identities stay unchanged. The mailbox tests check the reservation order and failure paths with a private counter. These tests use synthetic data. The budget covers desktop frame pixels only. Actual graphics memory use and vendor window behavior remain unmeasured.
