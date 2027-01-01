# The score dialog ID failed to compile

English | [中文](7735c8bd-e998-4f30-8df7-4ba3f02dc90a-score-modal-id.zh.md)

## Trigger and cause

Registering [Score in Studio](../../ui/src/main.rs) compiled the [exchange dialog](../../ui/src/score/exchange.rs) for the first time in the integration tree. The Windows debug build stopped at `Id::new(("score-exchange", self.kind))` with Rust error `E0277`. Formatting the previously unregistered source had passed without checking trait bounds.

The tuple included `Kind`, which implemented `Hash` but lacked the `Debug` bound required by egui's `AsId` in this build. This was a compilation defect. The dialog design did not change.

## Fix and verification

Deriving `Debug` for `Kind` kept the same ID components. The registered desktop compiled in the Windows test build. [The headless print dialog test](../../ui/src/score/tests.rs) passed on both runs, covering ID creation, cancellation and resubmission. Native dialogs and other platforms remain unverified.

The widget ID distinguishes dialog kinds. [Reply matching for reopened score dialogs](fcc68620-b981-4b5f-9401-88a93bcfa592-score-dialog-replies.md) uses separate request tickets.
