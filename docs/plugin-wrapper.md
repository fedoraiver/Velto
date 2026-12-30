# Use the plug-in wrapper on Windows x64

English | [中文](plugin-wrapper.zh.md)

The wrapper is a desktop panel for one placed instance. It brings the vendor editor, parameters, saved states and routing together. **Only start plug-ins you trust.** The [host worker](plugin-host.md) runs native code with your account privileges. Process isolation limits the impact of a crash but still permits file and network access.

## Open the right instance

1. On the desktop launched by the engine, [find the processor](plugin-discovery.md) and add it to a track. By default, a successful local catalog addition or replacement with a fingerprint requests an isolated start and then a view. In **Settings → Plug-ins**, switch off automatic opening for background use or automatic startup to make both steps manual.
2. For an enabled device already on a track, use the current `plugin.open_editor` mouse binding. The factory gesture is a double-click on the occupied instrument or effect button or the device name in Inspector. This can start a stopped instance even when automatic startup is off. Hover over the wrapper title or tab to check the instance ID if names match.
3. Wait for the host and editor separately. An open request can remain pending. Repeat gestures share the pending request. A supported editor must open or receive focus before the launch displays its native view. If opening is declined or fails, check **Inspector → Plug-in devices**. A stale reply cannot open a replacement instance.

Opening a project, restoring the desktop layout or receiving another client's placement leaves startup to you. Bypass, replacement, removal or a new host generation can dismiss the old wrapper. Check the current device before reopening it.

## Choose a view

| View | When to use it |
| --- | --- |
| **Native** | Show the approved worker window over the wrapper in the main studio. The running device must report `editor_supported: true`. |
| **External** | Use the worker's separate frame when the editor does not fit or positioning fails. This still requires a supported editor. A CLAP plug-in offering only a floating GUI cannot use this path. |
| **Parameters** | Browse the fields Velto can read. This is the initial view when the host reports no supported editor. Switching here normally hides an open native view. Closing the separate editor also returns the wrapper to this page. |

**Native** and **External** use the same worker frame. Both can request an editor locally. `editor_supported` means Velto can try to open a view. A VST3 plug-in can still fail to supply a compatible Win32 view. If positioning fails, Velto reports the problem and attempts to restore a separate window. Hover over the warning for details. If the window was lost or cannot be restored, use **Parameters** or Inspector. An empty parameter list is possible.

With transport stopped, a left mouse press inside a running instrument's native editor can briefly wake audio processing in either view. The plug-in decides whether to play a sound. Velto sends no MIDI for the click. If the keys stay silent, [check the instrument signal](plugin-host.md).

## Move, zoom and scroll

**Layout** (or **…** in a narrow panel) lets you float inside the workspace or dock left, right or bottom. Drag a floating title to move it and a corner to resize it. **Always on top** keeps it above ordinary workspace panels, below dialogs. Instances docked on the same edge share tabs. The desktop remembers placement and zoom by instance. The limit is 128 open wrappers.

The percentage menu offers 50–200% in 25-point steps. **Parameters** scales its text and controls within this wrapper. In **Native**, Velto asks VST3 and CLAP editors to apply the selected zoom along with the display scale. VST2 controls its own size. You can stay in **Native** at any percentage. Velto shows a hint if the editor reports a scaling error or does not support a zoom other than 100%.

When you open a native view, a floating wrapper fits the measured editor, title and toolbar within the workspace. You can resize it manually. Docked tabs keep their shared size. If the editor is larger than the available space, use the horizontal or vertical scrollbar beside the view to reach clipped controls.

The embedded view follows the wrapper as you drag its title in the main studio. Changing keyboard focus alone leaves it visible. A menu with known bounds or a higher panel temporarily hides each native view it overlaps, even if it covers only part of that view. The view returns when clear. Select an inactive tab to show its editor again.

A modal dialog, a popup awaiting layout, an unrelated drag, a drag-and-drop operation or minimization can temporarily hide all embedded views. The editors and their hosts stay open. Only the main studio client area supports embedding.

## Edit a parameter or add automation

- Search **Parameters** by title or address. The wrapper and Inspector share the `query` catalog for `parameters`. Standard native values are normalized startup readings. They do not follow every knob movement. Direct edits use `set_parameter` and require both `writable` and `undoable`. For mapped VST3 writes, check the approved [adapter mapping](adapters.md), current generation and state support. If the mapping is unavailable, standard rows may remain read-only with `fallback: adapter_unavailable`.
- Turn on **Automatable** to see effective automation targets for the current host generation. For a numeric target, **+ Lane** creates a source and binding in one `edit_curves` edit. The lane spans the project from beat zero at the startup value. For an existing lane, hover over **Automation** to find its ID and edit it in **Curves**. A read-only startup value can still support automation.
- In a [custom panel](studio.md), choose **+ Plug-in parameter → Choose parameter** for a device field. The binding needs a matching project, instance, class, address, provider and parameter source. **+ Fader** controls tempo, master gain or a numeric track or send parameter. It cannot make a plug-in field writable.

## Save and compare states

1. Open **Presets**. For a running instance with `can_save_state: true`, choose **Save plug-in state** and wait for the saved version to appear. Explicit capture is needed for VST2, CLAP and unreported VST3 edits. Check [state history](plugin-history.md) before stopping the host.
2. Choose **Set A** and **Set B** on two compatible saved versions. Clicking an empty A or B assigns the current saved preset if available. These temporary slots store references only. They never capture unsaved knob positions. The list matches the plug-in ID and, when present on the device, the state format version.
3. Click an assigned slot or a different version to request a project preset change through `edit_plugin_device`. Check the resulting device and host status before switching again. Recall can invalidate a running group. **Clear A/B** forgets the references. **Protect** retains a saved resource independently of the slots.

A changed, verified save or preset recall enters project history. Assignments disappear with the wrapper or a change of instance context. **Toolbar** lets you hide or reorder all six optional tools across wrappers. The desktop preserves an empty selection. Choose **Reset toolbar** to restore the defaults.

## Check routing and recover a group

- **MIDI / I/O** shows the device track, reported stereo inputs and outputs and available source routes. For a first-slot VST2 or VST3 instrument, expand **Instrument parts**. Name each part and assign distinct MIDI channels (1–16) and output pairs (1–16) supported by the device. OUT 1 stays on the device track. **Apply parts** submits `set_instrument_parts` and creates sends for additional outputs. Configure the corresponding channels inside the instrument.
- For sends and VST3 sidechains, open **Sends and inserts** on the source channel in **Mixer**. Use **Inspector → Plug-in devices** for host controls and the running instrument's signal report.
- **CPU and latency** shows device latency in frames. Hover for group and pipeline latency. CPU reads **Unknown** because the host supplies no CPU meter.
- **Bypass** edits the project. **Reload** offers group controls. Save first, then **Stop group** and explicitly start the device again. Stopping affects every instance in that group. **Restart group…** requires a failed generation with a verified checkpoint. See [host recovery](plugin-host.md) for fallback behavior.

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

This guide describes the [desktop implementation](../ui/src/wrapper.rs) and [worker placement rules](../engine/src/plugins/host/worker/surface.rs). Real plug-ins, display scaling, focus behavior, audio and MIDI remain unverified.
