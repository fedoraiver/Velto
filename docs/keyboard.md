# Keyboard and layers

English | [中文](keyboard.zh.md)

## Change or remove a shortcut

Open **Settings → Keyboard & Mouse** and select **Default** or a named layer. Edit the key or sequence, command, target layer, trigger and condition. Apply the change. For example, replace the Piano toggle with a two-step sequence, change its target to a layer you created, or use **Remove** to leave the keys free. A held layer ends when you release the original physical key or the window loses focus.

The [factory bindings](../assets/keyboard.json) and [key orders](../assets/keyboard-layouts.json) supply the initial configuration. Saved binding and layer lists each replace their defaults, including empty lists. Use **Restore defaults** to bring them back. The shortcuts in the table below describe the factory preset.

## Play from the computer keyboard

Select a track in the [studio](studio.md). Close Settings and click outside any text field. The current layer appears in the status bar or at the top of a detached window.

| Key | Result with the default bindings |
| --- | --- |
| F8 | Toggle Piano. Press A for MIDI note 60. The physical keys A W S E D F T G Y H U J K O L P play consecutive semitones. |
| Z or X in Piano | Lower or raise the next notes by one octave. |
| Hold F9 | Play Drums on channel 10 with A through L on the home row, starting at note 36. Release F9 to return to the previous layer. |
| Esc | First cancel a sequence or current interaction, or reset an active performance layer and release its notes. Otherwise the factory binding closes the last active floating window. |

Each window has its own layer stack. Two keys can play the same pitch. Releasing a key ends only the note that its original press started, even after changing layers, targets or octaves. Typing, switching focus, closing a window or replacing the configuration cancels held performance keys. Key repeats do not start additional voices.

Live input requires an engine with `midi_input`. The GUI uses a dedicated persistent connection to `/v1`. When the queue overflows, a request fails or a queued event expires, the client discards stale events and closes that connection. The engine must release its voices on disconnect. Check the status bar and press a new key to retry.

## Edit the keyboard

1. Open **Settings → Keyboard & Mouse**. Select Default or a named layer. **New layer** starts empty. **Copy layer** assigns the copy its own ID. Under **Layer settings**, change its name, icon, parent, fallback, condition or MIDI defaults. Deleting a layer removes switches that targeted it and detaches its children.
2. Select a key in the diagram, search or expand **All bindings**. **Add binding** also works for keys outside the diagram. Choose **Physical** for a fixed position or **Logical** for the key reported by your layout. **Record** captures up to eight combinations. Click **Use keys** to accept the sequence or press Esc to cancel.
3. Choose a command, edit its JSON arguments and set the trigger, priority, condition, label and color. For a layer switch, choose the destination from the list. Different conditions can share a key. Right-click a mapped note in the diagram to hear it, or click **Audition** to try the edited parameters. **Apply** saves the binding. **Duplicate binding** creates a draft with a separate ID.
4. Use **Export to clipboard** for a backup. **Edit JSON** opens the current configuration. **Import JSON** opens a blank field for pasted data. **Apply JSON** replaces both lists after validation. **Restore defaults** resets both lists. Desktop preferences save independently of the project revision and undo history. Active layers and temporary MIDI adjustments reset on restart.

## Map a scale

In **Settings → Keyboard & Mouse → Keyboard & Layers**, select Piano or create a layer. Turn on **Scale mapping**, choose **Major**, root **D**, starting octave **3** and **Home row**. The diagram updates immediately. A, S and D now start at MIDI notes 50, 52 and 54. K starts the next octave at 62. The layer's octave and transpose adjustments still apply to these pitches.

- **Piano keys** uses the physical order in the default Piano layer. **Home row** uses A through L. **Three rows** continues up to Q through P and then 1 through 0. **Custom order** accepts 1 to 64 different physical key names separated by spaces. Leave out modifiers and Esc. Mapping stops at MIDI note 127.
- **Override one key.** Click S, change its note or choose another command and click **Apply**. Changing the scale keeps the override. Remove it to follow the scale again. Existing bindings, including notes from older configurations, take precedence whenever their conditions match. Longer sequences still have priority. Turning off the mapping leaves your explicit bindings in place.
- **Settings.** The layer stores a `mapping` object. Its `root` is a pitch class from 0 (C) to 11 (B), and `octave` uses C4 = 60. Each key advances one scale degree. The `scale` options are `chromatic`, `major`, `natural_minor`, `harmonic_minor`, `dorian`, `phrygian`, `lydian`, `mixolydian`, `locrian`, `major_pentatonic`, `minor_pentatonic` and `blues`. The `layout` options are `piano`, `home_row`, `rows` and `custom`. For `custom`, supply the order in `keys`, for example `"a s d f g h j k"`.

## Switch for one shortcut or while holding a key

- **One shortcut.** Assign `layer.oneshot` to a key and choose a layer. Press and release the switch. **Once** stays visible in this window until you complete or cancel the next shortcut or press a key that doesn't match. Modifiers and repeats do not count. A multi-step shortcut counts as one. Releasing a key still ends its note after you return to the previous layer.
- **Tap-Hold.** In Default, select Space in the diagram. Keep **Play / pause**, choose **Tap-Hold**, select Piano and click **Apply**. Release before the threshold to play or pause. Hold through the threshold to use Piano until you release Space. **Hold on another key press** activates Piano before looking up the other key, even during a quick Space+A. Disable this option for timing alone. The default Space binding still runs immediately until you opt in.
- **Timing and cancellation.** Add `tap_hold` to a press binding. Its `layer` names the temporary layer. Set the threshold to 1 to 5000 ms. The default is 200 ms. `on_other_key` defaults to true. Timing starts on the last step of a sequence. Tap-Hold handles both the press and the release. On a tap, Velto rechecks the binding and installed action conditions. Esc cancels a pending sequence first. Otherwise it clears the window's layers and pending taps. Losing focus cancels temporary switches without firing a tap.

## Binding and layer rules

Velto stores the base bindings in `desktop.keys` and named layers in `desktop.layers`. Export your current configuration before trying this example. It replaces the entire keyboard configuration. For programmatic changes, read `get_settings` and preserve the other desktop fields when calling `set_settings`.

```json
{
  "keys": [
    {"id":"lead-switch","key":"f8","command":"layer.toggle","args":{"layer":"lead"}},
    {"id":"lead-once","key":"f7","command":"layer.oneshot","args":{"layer":"lead"}},
    {"id":"play-or-lead","key":"space","command":"velto.play","tap_hold":{"layer":"lead","threshold_ms":200,"on_other_key":true}},
    {"id":"settings","key":"ctrl+k ctrl+s","command":"velto.settings","when":"windowFocus"}
  ],
  "layers": [
    {
      "id":"lead","name":"Lead","icon":"L","fallback":"inherit",
      "mapping":{"scale":"major","root":2,"octave":3,"layout":"home_row"},
      "midi":{"target":"selected_track","channel":1,"velocity":100},
      "bindings":[
        {"id":"middle-c","key":"a","physical":true,"command":"midi.note","args":{"note":60},"label":"C4","color":[90,150,175]},
        {"id":"triad","key":"s","command":"midi.chord","trigger":"hold","args":{"notes":[60,64,67],"targets":["keys","pad"]}},
        {"id":"pedal","key":"d","command":"midi.sustain","args":{"targets":["keys","pad"]}},
        {"id":"expression","key":"f","command":"midi.cc","args":{"controller":11,"value":55,"release_value":127}},
        {"id":"up","key":"x","command":"midi.octave","args":{"delta":1}},
        {"id":"quiet","key":"f12","command":"midi.panic"}
      ]
    }
  ]
}
```

- **Bindings.** An ID identifies a binding within its layer. The GUI assigns missing IDs. The required fields are `key` and `command`. The optional fields include `args`, `when`, `physical`, `label`, `color` (RGB bytes), `enabled` (default true), `priority` (default 0) and `trigger` (`press`, `release` or `hold`). Within a layer, Velto chooses the longest eligible sequence. For identical sequences, it chooses the highest priority, then the last row. On key-down, Velto chooses one press or hold action and any release action. A hold runs once and can activate a temporary layer or play a note.
- **Conditions.** The [shortcut rules](studio.md) apply to both bindings and layers. An inactive layer is skipped. A shortcut can invoke an [installed action](automation.md) with an arguments object. Its own condition and the engine's trust and permission checks still apply.
- **Lookup.** Start at the top layer. With `inherit`, try the parent named by `extends`, then lower stack entries and Default. Parent cycles and unknown parents are invalid. At the first unmatched `block` layer, consume the key. At an unmatched `passthrough` layer, leave the key to the widget. Esc stays available.
- **Layer commands.** `layer.activate` replaces the stack, `layer.push` adds an entry, `layer.toggle` adds or removes the top entry, and `layer.hold` removes its own entry on release. Each takes `{"layer":"lead"}` with the desired ID. `layer.pop`, `layer.reset`, `layer.next` and `layer.previous` need no arguments. Cycling includes Default.
- **Routing.** In the layer's `midi` defaults or a key's `args`, set `channel` to a value from 1 to 16. Specify one `target` or an array of distinct `targets`. Use `selected_track` or track IDs. In **Layer settings**, use **+** beside **Target** to add track IDs and **−** to remove them. A key can override the layer's route. In the example project, press F8, hold D, then press and release S. The chord on keys and pad continues until you release D.
- **Notes.** For `midi.note` and `midi.note_on`, set `note` to an integer from 0 to 127. For `midi.chord`, supply a nonempty array of distinct integers in `notes`. You can override `velocity` with a value from 1 to 127. Key-up releases the whole group. A release-only note plays briefly. A paired `midi.note_off` uses the original trigger. On a separate key it releases each held group containing the specified pitch, or all held notes in this window if `note` is omitted. `midi.panic` clears this window's notes and controls.
- **Controls.** Hold `midi.sustain` for the pedal. Bind `midi.cc` with `controller` and `value`, optionally adding `release_value` for key-up. Use `program` with `midi.program_change` to select the sound of subsequent notes. Both `midi.pitch_bend` and `midi.aftertouch` take `value` and reset on release. See [Playing live notes](guide.md) for ranges and instrument mappings.
- **Adjustments.** Pass an absolute `value` or relative `delta` to `midi.octave` (−10 to 10 octaves), `midi.transpose` (−127 to 127 semitones), `midi.velocity` or `midi.channel`. Values stop at their limits. If any transposed pitch falls below 0 or above 127, Velto ignores the entire key press. `midi.target` takes `target` or `targets`. Adjustments affect future messages on the active layer in this window.
