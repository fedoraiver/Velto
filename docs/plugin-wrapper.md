# Use the plug-in wrapper on Windows x64

English | [中文](plugin-wrapper.zh.md)

The wrapper lets you open the vendor editor, adjust parameters, compare saved states and check routing for one placed instance. **Only start plug-ins you trust.** The [host worker](plugin-host.md) runs native code with your account privileges. A separate process limits the impact of a crash but still permits file and network access.

## Open the right instance

1. On the desktop launched by the engine, [find the processor](plugin-discovery.md) and add or replace an instrument or effect. By default, choosing a device with a fingerprint from the local catalog brings up a loading window. Once the edit succeeds, the desktop requests an isolated start and then a view. To start in the background without a loading window, open **Plug-ins** in **Settings** and switch off automatic opening. Switch off automatic startup to make both steps manual.
2. For an enabled device already on a track, use the current `plugin.open_editor` mouse binding. The factory gesture is a double-click on the occupied instrument or effect button or the device name in Inspector. This can start a stopped instance even when automatic startup is off. Hover over the wrapper title or tab to check the instance ID if names match.
3. Repeat gestures share a pending request. If the editor is already open, Velto brings it back into view and requests focus. You do not need to add the device again.

Opening a project, restoring the desktop layout or receiving another client's placement leaves startup to you. Bypass, replacement, removal or a new host generation can dismiss the old wrapper. A late reply cannot open a replacement instance. Check the current device before reopening it.

If the worker is running but its native editor will not open, check the instance in Inspector. Creating the view, attaching it, measuring its client area and showing it are separate steps. Velto can wait until attachment for the first usable size and honors valid resize requests from the plug-in. After an ordinary refusal, retry the same running instance without replacing the device. Older bridges may omit the failing stage.

## While the editor opens

On the next frame the studio can draw, look for a small window in the current theme, normally 320 × 140 points. Its title identifies the plug-in and track when available. The message follows the request as it waits for placement or the plug-in, starts the host, opens the editor and prepares the interface. Drag the floating title to choose where the wrapper opens. For a docked instance, progress appears at the saved edge without resizing the other tabs.

For a new embedded view, the loading window stays until Velto has measured the matching editor. The floating wrapper expands around the window's last center in about 200 ms, allowing for the title, wrapped toolbar and workspace edges. Turn off **Interface animations** to go straight to the final size.

On Windows x64, the [host](plugin-host.md) places the plug-in's own window below the toolbar once it can verify the visible area. You can use the controls as soon as that window appears. The editor can open without a captured image. On [macOS arm64](macos-plugin-editor.md), the wrapper still displays an image of the CLAP or VST2 editor and routes input to its Cocoa view.

Close the loading window to cancel just that opening request. The project edit and automatic background startup can still finish. If the request fails or times out, hover over a truncated error to read it before retrying.

| Button | What happens |
| --- | --- |
| **Retry placement** | After a rejected addition or replacement, resubmit that edit against its original revision. |
| **Check before retrying** | If confirmation is missing, Velto checks the project and revision before resubmitting. If either has changed, inspect the track before trying again. |
| **Retry** | Check the placed device again. Velto can retry the editor on the same running host or verify a stopped device against the catalog before starting it. A failed host requires a separate choice. |
| **Check status** | If the host is busy or still stopping, wait and check again. This only reads the host status. |
| **Restart plug-in…** | For a failed host with one device and a verified checkpoint, request a restart of that specific group. Unsaved changes can be lost. Once the device is running, open the editor again. |

For a shared host, review the affected devices in **Inspector → Plug-in devices** before choosing **Restart group…**. Without a verified checkpoint, **Stop group** clears the fallback for every member. Then start the devices you need. See [host recovery](plugin-host.md).

## Choose a view

| View | When to use it |
| --- | --- |
| **Native** | Show the live editor inside the wrapper. The running device must report `editor_supported: true`. |
| **External** | Use the worker's separate frame when the editor does not fit or positioning fails. This still requires a supported editor. A CLAP plug-in offering only a floating GUI cannot use this path. |
| **Parameters** | Browse the fields Velto can read. This is the initial view when the host reports no supported editor. Switching here normally hides an open native view. Closing the separate editor also returns the wrapper to this page. |

**Native** and **External** use the same worker frame. Both can request an editor locally. Switching between **Parameters** and **Native** keeps the same instance and reuses an open editor. If its size is still unknown, wait for the indicator to clear.

If Velto cannot position the window safely, it tries to restore the same editor in **External** view. You can also choose **External** if a vendor popup is missing or a control is hard to reach. Hover over a warning for details. If the editor cannot open or its window was lost, try **Parameters** or Inspector. An empty parameter list is possible.

With transport stopped, a left mouse press inside a running instrument's native editor can briefly wake audio processing in either view. The plug-in decides whether to play a sound. Velto sends no MIDI for the click. If the keys stay silent, [check the instrument signal](plugin-host.md).

## Move, zoom and scroll

**Layout** (or **…** in a narrow panel) lets you float inside the workspace or dock left, right or bottom. Drag the title to move a floating wrapper. **Always on top** keeps it above ordinary workspace panels, below dialogs. Instances docked on the same edge share tabs. The desktop remembers placement and zoom by instance. The limit is 128 open wrappers. Click the triangle to fold a floating wrapper. Only the triangle, title and close button remain. Click again to restore the window size, the available controls and the view of the same instance. A folded docked group keeps its tabs on one row. A folded loading window keeps the request pending. Closing it still cancels the opening request.

Drag an edge of a floating **Native** view to resize only the viewport. Use the horizontal and vertical scrollbars to reach clipped controls, even on a fixed-size editor. The wheel over the editor goes to the plug-in. Click a visible control to focus the editor. Windows handles keyboard input and mouse capture in the plug-in window.

In **Native**, the percentage menu and corner resizing appear only after Velto verifies zoom at the current display scale and editor size. VST2 controls its own size. If a change in effective scale leaves a VST3 or CLAP editor the same size or produces the wrong size, Velto uses the measured size and hides the zoom controls. At 100%, a plug-in that reports success but ignores zoom may only be detected after the first change. The wrapper explains errors and flags unsupported zoom when the request differs from 100%.

When zoom is available in **Native**, drag a corner of the floating wrapper to choose a proportional zoom. Release to request the displayed percentage. The percentage menu offers 50% to 200% in steps of 25 percentage points. In a narrow panel, look under **… → Zoom**. In **Parameters**, zoom scales the text and controls within this wrapper.

During a move, resize or fold, Velto can show a **read-only preview** of the editor. A shared GPU texture or a CPU copy can supply the image. If capture stalls, the last image may stay on screen. Without an image, the controls may disappear briefly. Wait for the native window to return at its confirmed position before editing. Clicks on a preview are never replayed. On Windows, Velto releases capture when there is no drag, resize, fold gesture or change to the visible area. During a transition, Windows may ask whether to allow capture without a border. You can decline and keep using the editor. A system border may be visible during capture.

Only the main studio supports embedding. Velto clips the native window around panels, menus and other controls above it. Switching apps, hiding the tab, minimizing, opening a modal dialog or covering the editor with unmeasured popups or more than eight regions can hide the window. The device stays running. Return to the tab or dismiss the obstruction to resume.

## Edit a parameter or add automation

- Search **Parameters** by title or address. The wrapper and Inspector share the `query` catalog for `parameters`. Standard native values are normalized startup readings. They do not follow every knob movement. Direct edits use `set_parameter` and require both `writable` and `undoable`. For mapped VST3 writes, check the approved [adapter mapping](adapters.md), current generation and state support. If the mapping is unavailable, standard rows may remain read-only with `fallback: adapter_unavailable`.
- Turn on **Automatable** to see effective automation targets for the current host generation. For a numeric target, **+ Lane** creates a source and binding in one `edit_curves` edit. The lane spans the project from beat zero at the startup value. For an existing lane, hover over **Automation** to find its ID and edit it in **Curves**. A read-only startup value can still support automation.
- In a [custom panel](studio.md), select **+ Plug-in parameter** and then **Choose parameter** for a device field. The binding needs a matching project, instance, class, address, provider and parameter source. **+ Fader** controls tempo, master gain or a numeric track or send parameter. It cannot make a plug-in field writable.

## Save and compare states

1. Open **Presets**. For a running instance with `can_save_state: true`, choose **Save plug-in state** and wait for the saved version to appear. Explicit capture is needed for VST2, CLAP and unreported VST3 edits. Check [state history](plugin-history.md) before stopping the host.
2. Choose **Set A** and **Set B** on two compatible saved versions. Clicking an empty A or B assigns the current saved preset if available. These temporary slots store references only. They never capture unsaved knob positions. The list matches the plug-in ID and, when present on the device, the state format version.
3. Click an assigned slot or a different version to request a project preset change through `edit_plugin_device`. Check the resulting device and host status before switching again. Recall can invalidate a running group. **Clear A/B** forgets the references. **Protect** retains a saved resource independently of the slots.

A changed, verified save or preset recall enters project history. Assignments disappear with the wrapper or a change of instance context. **Toolbar** lets you hide or reorder all six optional tools across wrappers. The desktop preserves an empty selection. Choose **Reset toolbar** to restore the defaults.

## Check routing and recover a group

- **MIDI / I/O** shows the device track, input and output bus counts including the main path, and available source routes. For a first-slot VST2, VST3 or CLAP instrument, expand **Instrument parts**. Give each part a name, a distinct MIDI channel from 1 to 16 and a distinct OUT. Match these assignments inside the instrument. OUT 1 stays on the device track.
- For a secondary part, enter the output number or click the button for the last output, such as **OUT 32**. The numbers can skip unused outputs. If the layout is unknown, existing assignments stay visible. Start the instrument to check its outputs. **Apply parts** sends `set_instrument_parts` and creates the additional returns.
- For sends and [sidechains](plugin-host.md), open **Sends and inserts** on the source channel in **Mixer**. Open **Plug-in devices** in **Inspector** for host controls and the signal report for the running instrument.
- **CPU and latency** shows device latency in frames. Hover for group and pipeline latency. CPU reads **Unknown** because the host supplies no CPU meter.
- **Bypass** edits the project. **Reload** offers group controls. Save first, then **Stop group** and explicitly start the device again. Stopping affects every instance in that group. **Restart group…** requires a failed generation with a verified checkpoint. See [host recovery](plugin-host.md) for fallback behavior.

If a group is still running after a desktop disconnect, explicitly reopen the instance from the original desktop. The engine verifies the desktop process, project, working copy, uninterrupted permissions, instance, fingerprint and host generation. This check permits one open request. Old callbacks, shortcuts and automatic save permissions stay expired. If verification fails, try **Save plug-in state** for each instance, then save the project. Keep the group running if saving fails. Stopping or restarting can lose unsaved sounds. For a failed host, check [individual instance diagnostics](plugin-host.md).

## Bind workspace actions

Use the [action catalog](../engine/src/automation/common_edits/wrapper.rs) in bindings or custom buttons. Keep the effective `key`, `command` and `when` together. For `execute_action`, pass only the instance ID in `arguments` or omit it when exactly one running plug-in is on the selected track. Mouse bindings can use the hit instance. The engine supplies the generation. A stopped instance is unavailable. An ambiguous selection requires an explicit ID. For example, replace `fx` with a running instance ID.

```json
{"op":"execute_action","id":"plugin.wrapper_parameters","arguments":{"instance":"fx"},"window":"main"}
```

| Action | Effect on the current instance |
| --- | --- |
| `plugin.wrapper_parameters` | Open the wrapper on Parameters or switch the existing wrapper to that page. |
| `plugin.wrapper_native` | Show an already open editor in its existing wrapper. |
| `plugin.wrapper_standalone` | Return that editor to its own window. |
| `plugin.wrapper_close` | Dismiss the wrapper and request a separate frame for any open view. This action sends no editor close or save command. |

The title bar's **Close wrapper** button can explicitly close the native editor. If VST3 automatic saving was separately approved, closing can commit a verified change. Neither close path stops the host.

These session actions require a current desktop context and queue a UI event for the focused desktop window or the specified `window`. Success cannot confirm a visible change. Scripts need `actions.invoke`, `ui.write` and `windows.control`. Actions grant no permission to start a host, open a native editor or send placement coordinates. Only the verified desktop can position an approved open editor.

## Desktop integration

- For a new embedded view, the verified desktop sends `control_plugin_editor` with `action: open` and a nonzero `embed_ticket`. This optional field is valid only for `open` and `close`. To cancel before the first accepted placement, send `close` on the same connection with the same instance, generation and ticket. A ticket grants no permissions.
- An external launch uses `external_ticket` instead. Supply at most one ticket. Only the original connection, instance, generation and ticket can cancel that launch. A late result after cancellation or loss of authority destroys the view. The first accepted placement, including `surface: null`, ends the ticket. A normal close without a ticket can retain an eligible CLAP view.
- A verified desktop can receive `editor_watch` on a launch reply and `plugin_editor_events` on a successful `sync`. The phases `host_ready`, `window_created` and `client_measured` only advance the next status read. When no event arrives, the desktop keeps polling. Stale watches, project revisions, generations and tickets are discarded.
- In `place_plugin_editor`, a visible [surface](../protocol/src/editor_surface.rs) requires `surface.stream` for the current editor and client size. The worker subtracts up to eight regions in `surface.occlusions` from the native window. Coordinates are physical pixels from the main client origin, left and top inclusive, right and bottom exclusive. Use `visible: false` to suspend the view or `surface: null` for a separate window.
- Use matching engine and worker builds with [private IPC version 23](../engine/src/plugins/host/ipc.rs). The [VST3 bridge](plugin-host.md) must provide ABI 9 and all four required exports, including `velto_vst3_abi_9` and `velto_vst3_editor_window_v2`.

This guide describes the [desktop implementation](../ui/src/wrapper.rs) and [worker placement rules](../engine/src/plugins/host/worker/surface.rs). Real plug-ins, display scaling, focus behavior, audio and MIDI remain unverified.

## Interpret an isolated launch trace

Trace collection is off by default. For an isolated run, set `VELTO_EDITOR_TIMELINE_DIR` to a new absolute directory path. Each process records up to 512 observations within 180 seconds. The [offline reader](../tools/editor_timeline.py) matches an approved open request to its dispatch and worker events. It calculates durations separately for each clock. If you open an editor while the host is already starting in the background, the trace excludes startup time from your request. When the API combines vendor creation and state restoration, the trace reports one duration for both.

Texture records describe the first attempt to upload a preview. A shared GPU copy reports zero CPU mailbox upload bytes and a separate four-byte sample readback. Windows delivers input directly, so `first_frame`, `input_queued` and `later_frame` from earlier interactive texture traces cannot measure native input latency. In those traces, a queued event confirmed submission only. A later frame could reflect unrelated animation. Synthetic records and virtual clocks cannot establish real launch speed.

## What the isolated checks covered

An earlier Windows run passed 26 desktop checks using synthetic replies, local mailboxes and headless egui. These include [private status events](postmortem/20465f03-6b3a-4b38-b960-808ae32708e6-editor-watch.md), [cancelling a separate editor](postmortem/cf01d865-0e61-44b8-a158-60c3602973f1-editor-cancellation.md) and [retiring an unread texture](postmortem/1b29e042-b074-4952-ba13-8b12d177f2b5-retired-editor-texture.md). The [trace reader checks](../tools/test_editor_timeline.py) passed eight generated cases. Actual GPU transfers, native window focus, capture recovery, vendor behavior and launch speed still require separate validation.
