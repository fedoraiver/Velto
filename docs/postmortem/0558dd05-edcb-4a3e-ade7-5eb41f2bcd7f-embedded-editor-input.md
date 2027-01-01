# An embedded editor loses keyboard and pointer input during layout

English | [中文](0558dd05-edcb-4a3e-ade7-5eb41f2bcd7f-embedded-editor-input.zh.md)

## Symptoms and scope

Click a control on a displayed **Native** image, then press Tab, an arrow or Escape and continue typing. Focus could leave the editor. A fast drag ending outside the image could lose its press. A repeated layout could drop a release, and adjusting a control with the wheel could also scroll a large editor. These paths require a presented image. They cannot explain a failure to start a plug-in or open its editor.

## Cause and fix

The [texture client](../../ui/src/wrapper/texture.rs) collected input on each layout pass but sent it only after the [final layout](../../ui/src/wrapper.rs). In egui 0.36.2, `RawInput::take` gives events to the first pass. A later empty pass replaced the batch. The client now keeps one bounded batch for the same frame, widget, layer and image rectangle. Final focus, drag, stream, clipping and [occlusion checks](../../ui/src/wrapper/geometry.rs) still decide delivery.

The [input collector](../../ui/src/wrapper/texture/input.rs) also accounts for how egui processes events before drawing.

- `Focus::begin_pass` handles navigation before the widget sees keys. On gaining focus, request another layout so `Memory::set_focus_lock_filter` can arm the navigation filter before the next input batch. Release ownership on cancellation, including focus loss and recovery in one batch. Use the [shared clipboard key translation](../../ui/src/actions/clipboard_keys.rs) to recover the key press without forwarding clipboard contents. Forward committed text only while the editor owns the keyboard.
- Check the position of the press independently of the final pointer position. Coalesce consecutive moves to preserve room for releases in the [bounded input queue](../../local/src/editor.rs). A continuing drag can leave the image.
- egui smooths wheel input over several frames. Let the [Native viewport](../../ui/src/wrapper/native.rs) scroll through its bars so a wheel event over the editor cannot move the viewport on a later frame.

## Verification and limits

Static inspection traced egui's input, focus and layout order and the desktop's final dispatch. The [headless interaction cases](../../ui/src/wrapper/texture/tests/interaction.rs) named `texture_native_*` cover navigation and a configured desktop shortcut, a text field taking focus, a transient blur, clipboard strokes, committed text, repeated layout, a late occlusion, fast and dense drags and wheel smoothing. The cases use synthetic input and a same-process mailbox.

The initial macOS integration run at `8824c31f` passed 22 of 23 input cases, including all eight new cases and the Command and Control check. The [private placement test](../../ui/src/wrapper/texture/tests.rs) saw a different stream nonce after clicking the same 200 × 100 image.

That test committed every layout. When focus requests a discard during painting, egui's `Ui::is_visible` immediately returns false. The subsequent `Geometry::register` records an empty rectangle. Committing it retired the live stream before the second pass. The desktop already skipped discarded passes. The test and desktop now share [`Wrapper::dispatch_placements`](../../ui/src/wrapper.rs), including that guard. The test checks that the click triggers multiple passes, the original stream stays open and silent during a discard, and exactly one pass commits per frame. It still checks the nonce, one press and the resulting pixels.

The macOS rerun passed all 23 cases on the first attempt. The click triggered a second layout pass, kept the same stream and reached the client once. The next frame displayed the client's response. No actual window, plug-in, worker, clipboard or input method was exercised. The additional focus pass relies on egui allowing a second layout. See also [Studio capture during worker dispatch](29873241-085d-43c0-bdc7-e630af65ca88-studio-pointer-capture.md) and [refocusing a hidden editor](7a11085d-114c-488e-9abe-ae00e5384986-hidden-editor-focus.md).
