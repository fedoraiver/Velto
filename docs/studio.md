# Studio tour

English | [中文](studio.zh.md)

[Documentation](README.md) · [User guide](guide.md) · [Project home](../README.md)

Follow the [quick start](../README.md) to open a **copy** of [Glass Tide](../examples/Sketch.velto). Edits to clips, notes, tempo and track settings write straight to the open project. The shortcuts below assume the default key bindings.

## Set up the workspace

Use **View** to show a panel or focus its detached window. The default layout puts Transport at the top, Inspector and Browser on the left, Arrangement on the right, and the editors below Arrangement.

- **Dock and split.** Drag a tab to the middle of a panel to group the tabs. Drop at an edge to split the space. Drag the divider to resize. Use the vertical dots to move Transport. Press Esc to cancel a tab drag. Right-click an editor tab to maximize or restore its group.
- **Detach and pin.** Double-click a tab or choose **Detach** from its context menu. Turn on **Always on top** to keep the window visible over other windows. Use **Dock** or close the detached window to return the panel to the main window. You can also drag **Dock** to a target in the main window or choose a position from the adjacent menu.
- **Save a layout.** Open **Layout**, enter a name and click **Save layout**. Choose a saved name or try **Compose**, **Mix** or **Code**. Use **Settings → General → Reset workspace** to recover the default arrangement of panels.

## Build a panel

Open **View → Manage panels**. Select **New panel** to start empty, or select a panel and choose **Copy panel**. A copy of a built-in panel keeps its original content below your controls. You can remove that content. Give the panel a name, then choose how many controls fit on a row with **Columns**.

1. Choose **+ Number** and leave **BPM** selected. Drag the value or click to type. Transport and the new panel show the same project tempo. One completed edit adds one undo step.
2. Choose **+ Button → Choose action**. Find an action by name or ID. For example, choose `velto.export` to open the export dialog. Add another button for `velto.tap_tempo` and set **Label** to **TAP**. Tap at least twice. The panel shows an estimate and an **Apply** button even when Transport is hidden. Applying the estimate creates one undo step.
3. For a script button, select an action installed through the [trusted manifest](automation.md). Adjust its arguments and optionally enter a `when` condition and **Panel shortcut** such as `ctrl+k ctrl+j`. The shortcut works while the panel has focus. The action's own condition still applies. A missing action, invalid arguments or a false condition disables the button. Loading a panel never authorizes a script.
4. Add a **Fader** for tempo or master gain, a **Switch** for Loop or Metronome, or **Read-only status** for the selected track, beat or another context value. Select a numbered control to change its label, size, text color or order. Leave **Text color** off to follow the theme.
5. Choose **Track parameter** to bind a Number, Knob or Fader to track gain or pan, or a Switch to mute or solo. Controls read and write base values by track ID in the current project. A missing ID shows **Unavailable** and preserves your binding.

**Visible** hides or shows a panel. Turn off **Enabled** to remove it from **View** and prevent it from reopening in this workspace. You can disable all built-in panels. Double-click a custom tab to detach it and turn on **Always on top** in that window. The desktop saves the arrangement, window positions, sizes and individual pin settings locally for the next launch.

Named layouts share panel definitions. Renaming a panel preserves its ID. **Reset workspace** restores the built-in arrangement and keeps your panels available in **View**. **Delete panel → Delete from all layouts** removes that definition and its placements from local settings. Panel management leaves the project and its undo history unchanged.

## Configure mixer controls

Open **View → Manage panels → Mixer**. Choose **Arc**, **Ring** or **Minimal** for the pan knob and **Cap** or **Slim** for the gain fader. **Reset mixer controls** restores these controls and their interaction settings. In a custom panel, add **+ Knob** or **+ Fader** and choose settings separately for each control. Both also support **BPM** and **Master gain (dB)**.

- **Drag** a knob up to increase its value, or enable **Drag horizontally** and drag right. Faders follow the pointer during a drag. **Relative drag** starts at the current value and uses the desktop drag sensitivity. Double-click the knob or fader to restore the default of 0 for gain and pan or 120 BPM for tempo.
- **Click the readout** to enter a precise value. The editor shows the full value and allowed range. **Default value** fills in the reset value. Choose **Apply** to commit or **Cancel** to discard. Releasing a drag or applying a changed project value creates one undo step. Master gain is a session setting.
- **Automation** appears as a dot at the playhead value. The readout edits the base value. Add **+ Envelope** to a custom panel and select a track parameter for a read-only overview across project beats. It includes shared curve instances and shows the playhead position.
- **Level meter** shows two segmented bars. Set **Peak hold** to one second, three seconds or **Off**. A separate mark on each bar holds its highest level. Use **+ Level meter** to follow the master or a specific track in a custom panel.

## Edit a clip and play it back

1. In **Arrangement**, click the first clip, `Ripple`, on **Glass Keys**. **Browser** also lets you select tracks and clips, or jump to a section by name.
2. Click the ruler to seek. Drag across it to set a loop range, then press **L** to enable looping. **Inspector → Loop range** offers **Use clip** and **Entire song**. Press **Space** for play or pause, **Home** to stop and rewind, and **M** for the metronome.
3. In **Transport**, choose **Grid**. Values are in beats, so **1/4** divides each beat into four steps. Hold Shift while dragging to bypass snapping. Use the wheel to scroll, Shift+wheel to scroll horizontally, Ctrl+wheel to zoom under the pointer, or drag with the middle button to pan. Press **F** to fit the timelines.
4. Press **2** for Draw. In **Piano roll** (F2), click an empty cell to insert a note, or drag across cells to choose its length. Drag a note to move it and drag its right edge to change its length. The bottom lane edits velocity. If it is hidden, make the panel taller and check **Settings → Appearance**.
5. Press **1** for Select. Drag a rectangle through several notes, Shift-click to toggle individual notes, or click a piano key to select all notes of that pitch. **Q** quantizes selected starts to the current grid. With no notes selected it quantizes the entire clip. **3** selects Erase.
6. Press **Ctrl+Z** to undo a change or **Ctrl+Shift+Z** to redo it. A drag previews locally and commits once on release. Any client connected to this session can undo the last edit.

**Clip edits and pattern edits have different scopes.** `Ripple` repeats a two-bar pattern twice. Editing a note through the piano roll or step editor targets the displayed occurrence. The engine gives the clip its own pattern when needed, so another placement such as `Coda` keeps its notes. To change all references together, edit the shared pattern in **Source** before detaching it.

## Arrange, sequence and mix

| Panel | Controls |
| --- | --- |
| Arrangement | **Ctrl+T** adds a track. Drag its header to reorder. Draw in an empty lane to add a clip, or double-click empty space with Select. Drag a clip across tracks to move it, Ctrl-drag to copy, or drag its right edge to resize on the beat grid. Right-click inside a clip to split it or trim either end at the snapped position. Hold Shift to bypass snapping with the default gestures. |
| Inspector → Automation | Choose gain or pan. **Read** shows the curve value at the playhead. Use **Add point at playhead**, select a point on the graph and edit its beat, value or curve. Select **Write** and drag the fader below the graph to record changes at observed playhead beats. Release to commit one undo step. Long drags are sampled down to at most 64 beats per gesture. Playback and exports still use base values. |
| Inspector | Edit the selected track's name, color, sound, gain, pan and output. Adjust clip start, bar count and transposition. Select a note in Piano roll to edit pitch, velocity, start or length. |
| Steps (F4) | Choose the bar within the clip, steps per beat and lowest MIDI key for the 12 rows. Click a pad to add or remove a note. Right-click for an accent. A dot marks an off-grid onset that toggling the pad preserves. |
| Mixer (F3) | **M** mutes a track and **S** solos it. Drag the pan knob or gain fader. Double-click either to reset it to zero. Route a track to another track or the master output. The master fader affects playback and files exported through the master. |
| Source (F5) | **Validate** checks the local draft. **Save project** submits the text with its starting revision. If the project changed, copy your edits before discarding the draft and merging into the new text. |
| Actions (F6) | Choose an engine operation, edit its JSON arguments and click **Run**. **Load current values** replaces the arguments with a fresh template. The other columns show the schema and response. |

With **Select**, drag from empty space in Arrangement across lanes or Alt-drag from inside a clip. The rectangle selects notes that overlap the highlighted beats on those tracks. Delete and transpose affect the complete notes, including sustained notes that cross an edge. Duplication shifts them by the range width within each original clip. A change that would exceed any clip boundary fails for the entire selection. Each edit takes one undo step. The arrangement range clears on a new project revision.

In the arrangement or piano roll, **Ctrl+D** duplicates the selection, **Delete** removes it and the up and down arrows transpose by semitones. The piano roll follows selected notes by ID when edits change their order. Deleted notes drop out of the selection.

## Manage files and preferences

- **File** lets you create or open a project, revisit recent files and save a copy without switching projects. Relative paths start in the current project folder. Switching projects clears the session history for all connected clients. Save or discard any draft first.
- Choose **File → Save project ID** to keep an older project's temporary ID across restarts and file moves. This adds one undo step. The command is available for a valid project with no saved ID and no unsaved Source draft. New projects and copies get their own IDs automatically.
- Use **File → Save as template** to name a reusable snapshot. Choose **File → New from template**, select the name, enter a new `.velto` path and click **Create project**. Use **File → New project** for a blank project.
- **Import MIDI** replaces the current arrangement and can be undone. **Export MIDI** writes note data.
- **Export audio** opens the [export queue](guide.md). Choose the full mix or select tracks and buses. Set the [format and bit depth](export-formats.md), sample rate, folder, names, beat range and signal path, then click **Add to queue**. Reopen this window to check paths and progress, cancel a job or retry a failure under a new name.
- Open **Settings → Appearance** to customize the theme.
- **Settings → Toolbar** lets you add, remove and reorder actions. **Mouse** controls zoom direction, right-click erase, double-click drawing, Shift snap bypass and drag sensitivity.
- Desktop preferences save outside the project and its undo history. **Settings → General** switches the interface language. Engine diagnostics, command names and operation descriptions stay in English.

## Customize the theme

Changes preview immediately and save with the desktop. **Graphite**, **Paper** and **High contrast** change the base palette and keep your sizes and overrides. **Reset theme** restores all appearance defaults, including 100% interface zoom. It leaves layouts, shortcuts, script permissions and project history alone.

1. In **Palette**, select a color swatch to edit it. **Interface zoom** scales the desktop from 75% to 200% without changing timeline zoom. **Reduce motion** removes control transitions, animated scrolling and cursor blinking.
2. In **Type**, change the base font size or set individual sizes for titles, parameters, values, units, timecodes and icons. Values default to monospace. The desktop uses an installed Chinese font for characters missing from its bundled fonts.
3. In **Sizing**, adjust spacing, corners, stroke width, shadow blur, track and key heights, the velocity lane and mixer dimensions. Sizes are in logical points before interface zoom.
4. In **States**, edit hover, pressed, selected, focus and error colors or disabled opacity. In **Components**, customize controls, tabs or the timecode. Check a property to override it or edit its swatch or slider directly. Uncheck it to follow the theme again.
5. In **Panels**, select a built-in or custom panel. Its text and corner overrides take precedence over component values inside that panel. The same settings follow the panel when detached. **Reset panel style** clears only the selected panel's overrides.

Use **JSON → Copy theme JSON** to export the theme. To replace it, paste a theme object and choose **Apply JSON**. Missing fields use defaults. Invalid JSON leaves the active theme intact. Older flat themes still work. For example, this theme changes the base font, highlights focused controls and rounds corners only in the mixer.

```json
{
  "font": 14,
  "semantic": {"focus": [92, 190, 223, 255]},
  "panel_overrides": {"mixer": {"radius": 8}}
}
```

The [local settings API](guide.md) stores this object under `desktop.theme`. Read the complete desktop before replacing it. The optional `typography`, `semantic`, `components` and `panel_overrides` fields store overrides. Panel keys are stable IDs such as `mixer` or `custom.8`, independent of the display language.

## Customize shortcuts

1. Open **Settings → Keyboard & Layers** and search by name, command ID, key or condition. Choose **Add binding** or select an existing row and click **Duplicate binding**. See [Keyboard and layers](keyboard.md) for live playing and layer switches.
2. Type a key sequence, or choose **Record**, press the keys and click **Use keys**. Esc cancels recording. Separate up to eight combinations with spaces. For `ctrl+k ctrl+s`, press Ctrl+K, then Ctrl+S. You can keep Ctrl down or release it between steps.
3. Edit `when` to limit where the shortcut works. Expand **Context keys** for the available names. Use `!`, `&&`, `||`, parentheses, `==` and `!=`. For example, `panel == piano && notesSelected && !playing` requires selected piano-roll notes and stopped or paused playback. An empty condition adds no restriction. An invalid expression or unknown key such as `!terminalFoucs` shows an error and disables that binding.
4. Set **Priority** and click **Apply**. For identical sequences, the last matching binding at the highest priority wins. A longer enabled sequence takes priority over a shorter prefix. The status bar shows the pending keys.

Menus and tooltips show the shortcuts available in the focused window for the current panel, layer and selection. Multiple sequences for one command appear separated by `/`. Click a panel tab to give it focus. After changing or removing a binding, close Settings to see the updated shortcuts. To replace a script's manifest shortcut, also turn off **Use default** under **Extensions**.

The settings file stores an ordered array in `desktop.keys`. These example rows use the two default Delete bindings and add a shortcut to open Settings.

```json
[
  {"key":"delete","command":"note.delete","when":"pianoRollFocus && notesSelected"},
  {"key":"delete","command":"clip.delete","when":"arrangementFocus && clipSelected"},
  {"key":"ctrl+k ctrl+s","command":"velto.settings","when":"windowFocus && !textInputFocus"}
]
```

Text fields keep their own editing keys. The app checks conditions at each step and ignores key repeats. Press Esc, switch panels or windows, or wait two seconds to cancel a sequence. An unmatched continuation also cancels the sequence. Its key never triggers a second shortcut on its own.

## Run scripts and macros

Open **Settings → Extensions** to inspect actions loaded from the engine's trusted manifest. The [automation guide](automation.md) walks through installing the example on a project copy.

- **Choose where to run it.** Enable **Menu**, **Toolbar** or **Context menu** for each action. Turn off **Use default** to disable its manifest shortcut. In **Keyboard & Layers**, you can bind the same action ID to a different sequence. The action's own condition must still hold.
- **Set arguments.** Adjust the controls that the action provides or edit the JSON object in **Arguments**. Click **Run**. For the example `user.humanize_notes`, select notes in Piano roll first.
- **Check progress.** Click **Refresh** under **Jobs and logs** to see the job state, output and errors. **Cancel** requests cancellation of a running job.
