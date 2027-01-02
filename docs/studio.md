# Studio tour

English | [中文](studio.zh.md)

[Documentation](README.md) · [User guide](guide.md) · [Project home](../README.md)

Follow the [quick start](../README.md) to open a copy of [Glass Tide](../assets/templates/Sketch.veltopack). In a managed session, check the active workspace before editing. Other editors in a shared workspace can see your changes before you save. **File → Save** writes everyone's pending changes in that workspace to the shared `.veltopack`. In a direct fixed-port session it saves the working copy shared by all clients. The shortcuts below assume the Velto factory bindings.

To start with a different project on Windows, double-click `target/use/velto-gui.exe`. Choose **New project**, **Open project** or one of up to ten **Recent projects**. The list combines successful selections on this computer with recent packages from the default settings. A recent entry never creates a missing file or grants access to its external media. If the Manager cannot open the project, retry or choose another file.

## Set up the workspace

Errors and action feedback follow the pointer without blocking clicks. A message stays visible for 0.5 seconds by default. In **Settings → General → Notification duration (seconds)**, choose 0 to 5.0 seconds in steps of 0.1. Set it to 0 to hide all temporary bubbles immediately. Increasing it later shows only new messages. If the pointer is unavailable, look at the top center of the window. Open **Messages** on the status bar for the current project diagnostic and the last 20 messages in this session. Connection, recording and progress indicators remain visible.

Use **View** to show a panel or focus its detached window. The default layout puts Transport at the top, Inspector and Browser on the left, Arrangement on the right, and the editors below Arrangement. Drag the Settings title bar to move the window. Choose a category on the left and scroll the right pane independently. A narrow window keeps search visible and replaces the sidebar with a category picker. In the default theme, Velto floating windows have the same blue title bar as Settings. Click the triangle on the left to shrink the window to its title and two buttons. You can still drag the title. Click the triangle again to expand the window. A collapsed confirmation dialog still blocks the workspace. The entire × button highlights on hover. Release the pointer outside it to cancel the click.

With the Velto defaults, press **Ctrl+Shift+F** to focus Settings search. Rebind or clear `velto.search_settings` in **Keyboard & Mouse**. Search in English or Chinese, use pinyin initials or enter a shortcut such as `Ctrl+S`. Searching by key shows effective bindings. If you cleared a binding, search by action name instead. Select a category to narrow the results. The counts beside each category show how many matches it has.

Search for "notifications" to edit the bubble duration in the results or "buffer" to find the audio buffer settings. **Go to setting** opens the original editor and highlights the destination. **Back to results** restores the query and scroll position. If a binding edit is in progress, apply or cancel it before switching keyboard layers. Searching never starts a scan or switches devices. Ordinary preferences save automatically. Apply backups, device changes and plug-in paths explicitly on their own pages.

Use **Only modified** to review changes. Reset a single setting in its row or confirm a reset for the page, group or all supported preferences. **The selected scope includes settings hidden by the filter.** Resets leave your bindings intact, including any you cleared. They also preserve presets, permissions, device and backup settings, plug-in folders and drafts. With the default bindings, **Esc** clears active filters before it can close Settings. Menus and text composition take priority.

By default, **Esc** closes one floating window at a time, starting with the last one activated. Hovering, pinning a window or clicking the arrangement background leaves the order intact. Text editing, drag cancellation and menus take priority. A detached panel returns to its group. With no eligible floating window, the main window and docked tabs stay open.

Drag empty title bar space to move the main window. Double-click there or click the maximize or restore button once, even with Settings open. Hovering over Velto's maximize button highlights it without opening Windows Snap Layouts. Click the Velto logo to compare GUI and engine builds. A mismatch also triggers a warning. Set the title bar height and controls in Settings. Hovering highlights an enabled control without activating it. The close button turns red. New desktops and **Reset title bar** use a 32-point bar, 36-point window buttons, the Velto wordmark and theme colors. **Menu** stays compact with **Settings** beside it. Saved choices take precedence.

Drag a panel tab to preview the layout. For Transport, drag the vertical dots on the left. The label beside the pointer, blue outline and translucent fill show the proposed position. Release over the target to apply the change. Press Esc to cancel. If the main window loses focus during a tab drag, the original layout returns.

- **Reorder tabs.** Drag a built-in or custom tab along its tab bar or onto another group's tab bar. The tabs shift and **Insert tab at** shows the position number. If the number stays the same near the middle of a tab, drag a little farther. In a group with several tabs, you can also right-click a tab and choose **Move left**, **Move right**, **Move to first** or **Move to last**. Velto saves the order with the layout.
- **Join or split a group.** Drag to the center of another panel's content to join its group, or near a content edge to split just that group. Drag the divider to resize. Right-click an editor tab to maximize or restore its group.
- **Dock along the whole window.** Drag to the top bar or bottom status bar to span the workspace, or aim for the arrow halfway down either side. To dock without dragging, right-click the tab and click **Dock to window top**, **Dock to window bottom**, **Dock to window left** or **Dock to window right**. Hovering leaves the layout unchanged.
- **Detach and pin.** Double-click a tab or choose **Detach** from its context menu. The panel floats inside the main Velto window. **Always on top** pins it above ordinary floating panels within Velto. Releasing a tab outside the main window also detaches it, but the panel still floats inside Velto.
- **Dock a floating panel.** Close the floating window or click **Dock** to return the tab to its original group. Velto places the tab next to its original neighbors or at its saved position if both are gone. If detaching the last tab removed a divider, Velto restores its side and split ratio next to the surviving panels. Changes you made elsewhere stay in place. If the original location is gone, Transport and Arrangement return at the top, Inspector and Browser on the left, and other panels at the bottom. To choose a different destination, drag **Dock** to a tab bar, panel or workspace edge, or use **Layout** to choose a side or **As tab**.
- **Move and resize.** Drag a title bar or resize a floating panel inside the main window. Floating panels cannot move independently to a second display or stay above other applications. To recover a panel, open **View → Manage panels**, select it and choose **Dock**.
- **Save a layout.** Open **Layout**, enter a name and click **Save layout**. Choose a saved name or try **Compose**, **Mix** or **Code**. Use **Settings → Workspace and Toolbar → Reset workspace** to recover the default arrangement of panels.

Open **Menu** to reach the main menus. If you turn off the compact layout, the menus expand when space permits. Transport keeps playback and **TAP** near the left edge. The timecode frame fits one line of text and stays vertically centered as you resize the panel. Open **More controls** (the three horizontal dots) for any controls that no longer fit, including toolbar actions. Widening the panel brings them back in your saved order.

Click **TAP** in Transport to open **Tap tempo**. The opening click does not count. In the window, click **TAP** once per quarter note. You can also press **T** to open the window and count the first tap, then keep pressing **T** in time. After at least two taps, check the estimate and click **Apply**. A change to the project's initial tempo takes one undo step. **Restart tapping** clears the estimate. Closing the window ends the tapping sequence. To set the tempo directly, click the BPM value in Transport and type, or drag the value and release.

Click the signature beside BPM. Choose **Initial meter** or **From bar** and set the numerator and denominator. For 7/8, enter `2+2+3` in **Groups**. Leave **Accents** blank to follow those groups or enter your own grouping. **Apply time map** saves the change. Use **Time map** to edit several changes together or remove a change.

In Arrangement, click a track header to select the track. Hover over the header to read the full name and gain when space is tight. Drag the vertical divider beside the timeline grid to resize all track headers together. With the default bindings, double-click it to restore automatic width. Velto saves the width with the layout.

In Arrangement and Mixer, click **M** to mute a track or **S** to solo it. Turning one on clears the other on that track. Turning one off leaves both off. Several tracks can solo together. Only the active M or S button changes color. Track headers, color strips and timeline rows keep their colors. Clips muted or excluded by solo appear dim. To clear both states across the project in one undo step, click **Clear M/S** above the track headers (**M/S** when narrow) or choose **Edit → Clear all mute and solo**.

Drag a header to preview the new order. Neighboring rows slide aside as you cross an insertion point. Clips, highlights and expanded automation lanes move with their tracks. Dragging keeps the current track, clip, note and range selections. Press Esc or release outside the track area to cancel. Release at a new position to reorder in one undo step without changing the track's output. As with other project edits, the new revision clears the Arrangement range.

At low zoom, dense clips combine overlapping note marks of the same pitch in their thumbnails. Zoom in or open the piano roll to see individual notes. During playback, Arrangement and the piano roll draw the playhead between consecutive engine positions. This can put the line one update behind the position used for edits. Turn off **Interface animations** to show the latest reported position directly.

## Manage workspace changes and close the project

The center of the title bar shows the project name. If the package filename differs and there is enough room, it appears after the name. Hover over the title to check the full path. A dot to the right of the text means this window has unapplied **Source** text or the working copy has unsaved changes. Hover over the dot for **Unsaved changes**. The system window title also ends in `*`.

### Keep, discard or submit a draft

In a managed session, open **Settings → Collaboration → My draft**. Check **Actor ID** and the workspace. Owners and Editors with direct editing rights default to the shared workspace. An independent workspace keeps a separate draft and history. A [connected client](collaboration.md) chooses its workspace when binding. Contributors work independently and submit proposals.

Apply local Source edits with **Save project** first. Choose **Refresh** and compare **Draft base** with **Shared revision**. If the draft is behind, choose **Preview sync** and check the diff. **Sync workspace** merges the latest saved version while keeping your draft edits. Other workspaces' unsaved edits stay out.

- **Keep my draft** retains the workspace draft locally without publishing. The dot can remain visible.
- **Discard my draft… → Confirm discard** drops pending changes and reloads the latest saved version. Check who else is using this workspace before discarding.
- When **Submit for review** is available, enter a single-line **Proposal title** of 1 to 256 UTF-8 bytes. The proposal shares a fixed text diff. Later edits leave it unchanged. Draft proposals cannot include private resources or changes to media references. Check **My drafts pending review** for the title, ID and any warning.
- In **My drafts pending review**, choose **Update proposal…**, check the title and select **Confirm update** to submit your current draft as a new version. **Withdraw proposal… → Confirm withdrawal** ends review and keeps your draft.

To review a submission, open **Collaboration → Proposals → Review proposal**. Check the author, proposal version, saved revision and **Project diff**. An author can update or withdraw a pending draft proposal. If the version changes, read the new diff before deciding. **Accept proposal** publishes only the reviewed changes. **Reject proposal** leaves the package unchanged. An authorized reviewer can still reject an outdated proposal.

Drag the title area of any Velto window or dialog, including **Open project** and **Save As…**, to move it. Modal dialogs keep blocking the underlying controls while you move them. System file pickers and plug-in editors use their own window controls.

### Close a managed project

In a shared workspace, **Keep shared workspace and close** lets collaborators continue. With unapplied Source edits, **Discard local Source edits and leave workspace** drops only the text in this window. Apply those edits first to see the workspace choices. **Commit to project** saves everyone's workspace changes and requires save permission. To use **Discard my draft**, you must have management rights and be the only connected editor. All pending edits and retained history must be yours. The engine checks again when you click. You can leave an idle MIDI port connected.

In an independent workspace, if **Close project?** reports local Source edits, choose **Review source** or **Apply to my draft** before keeping or committing. If the starting revision changed, copy your text before reloading and merging. **Discard my draft and local Source edits** drops both.

Choose **Commit to project** to publish the workspace changes, **Keep my draft** to resume later or **Discard my draft** to abandon the changes. **Stay open** returns to the editor and cannot cancel a request already sent to the engine. After a conflict, check your draft before retrying. If disconnected, reconnect first.

After you close the managed desktop and the last collaborator disconnects, Velto releases the plug-in hosts and engine for a clean project without waiting five minutes. If it still appears in **Settings → Sessions**, reopen the existing session to check pending work and [save any plug-in changes](plugin-history.md) before closing again.

### Review workspace history and Git snapshots

Open **Settings → Collaboration**. Choose **Workspace history** for a single transaction or **Git snapshots** for a saved version. Check the actor and transaction name or the commit message, author and committer. A saved version can include several people's work.

- **Undo or redo in order.** In **Workspace history**, check the transaction ID, participant and **Applied** or **Undone** state. **Undo latest** and **Redo next** appear on the corresponding steps. These can be someone else's edits.
- **Save with a message.** In **Git snapshots**, enter a **Snapshot message (optional)** and choose **Save snapshot**. This saves the whole workspace to the package. When there are changes, Velto creates a Git commit and retains undo and redo.
- **Reverse one change.** On an applied transaction or a commit, choose **Preview revert**. For each conflict, choose **Keep current**, **Use original** or **Edit manually**. A `project:source` conflict covers the whole project text. Choose **Preview resolutions** and inspect the full diff. Once no conflicts remain, **Apply revert** adds the reversal to the draft. Save separately to publish it.
- **Mark a backup.** In **Git snapshots**, choose **Add tag…**, enter a new name and choose **Create tag**. An existing tag keeps its original target. Check the target before using **Delete tag… → Confirm tag deletion**.
- **Restore a version.** Preserve pending work first. Select the saved version and choose **Preview restore**. **Restore snapshot** replaces the current workspace contents with the selected version. To recover a separate package from an automatic backup, use **File → Recover backup**.

### Set workspace history limits

In **Settings → Backups and History**, enter limits under **Steps or commits** and **Bytes**. Leave a field blank for no limit. Enter `0` to retain no earlier entries for that limit. The fields below belong to `desktop.history`.

| History | Count limit | Size limit | Defaults |
| --- | --- | --- | --- |
| **Undo while open** | `runtime_steps` | `runtime_bytes` | 20 steps, unlimited bytes |
| **Undo after closing** | `persisted_steps` | `persisted_bytes` | 20 steps, unlimited bytes |
| **Local Git history** | `git_commits` | `git_bytes` | Both unlimited |

Git limits apply only to repositories without remotes. Under **History storage**, the default is **Local app data** (`storage: "local"`). **Inside the project package** (`"package"`) includes the shared workspace's retained undo and redo steps on save. Only the Windows account that saved them can restore them. Recovery logs and independent drafts stay local. **Beside the project package** (`"adjacent"`) and **Custom folder** (`"custom"`) require authorization. For a custom folder, enter an absolute local path in `directory`. Choose **Apply history settings** and reopen the workspace. See the [operation guide](guide.md) for API access.

### Recover an interrupted workspace

Velto records unsaved workspace edits in a write-ahead log (WAL) and takes periodic snapshots. Draft recovery is independent of the undo limits. For example, setting `persisted_steps` to `0` still allows draft recovery. Check the recovered contents before saving.

Only the verified desktop can respond to the **Recover an earlier workspace?** prompt. The workspace may include other people's changes. **Restore to my draft** leaves the saved package untouched. If Velto cannot verify the original package version, the recovered draft is isolated. You cannot commit it to the original or submit it for review. Choose **File → Save a copy…** and a new package path to save it as a project.

Choose **Back up the workspace and open the saved version** to preserve a separate backup and continue from the saved package. If restoration is unavailable, you can still take this option or cancel.

## Build a panel

Open **View → Manage panels**. Select **New panel** to start empty, or select a panel and choose **Copy panel**. A copy of a built-in panel keeps its original content below your controls. You can remove that content. Give the panel a name, then choose how many controls fit on a row with **Columns**.

1. Choose **+ Number** and leave **BPM** selected. Drag the value or click to type. Transport and the new panel show the same project tempo. One completed edit adds one undo step.
2. Choose **+ Button → Choose action**. Find an action by name or ID. For example, choose `velto.export` to open the export dialog. Add another button for `velto.tap_tempo` and set **Label** to **TAP**. Tap at least twice. The panel shows an estimate and an **Apply** button even when Transport is hidden. Applying a different tempo creates one undo step.
3. For a script button, select an action installed through the [trusted manifest](automation.md). Adjust its arguments and optionally enter a `when` condition and **Panel shortcut** such as `ctrl+k ctrl+j`. The shortcut works while the panel has focus. The action's own condition still applies. A missing action, invalid arguments or a false condition disables the button. Loading a panel never authorizes a script.
4. Add a **Fader** for tempo or master gain, a **Switch** for Loop or Metronome, or **Read-only status** for the selected track, beat or another context value. Select a numbered control to change its label, size, text color or order. Leave **Text color** off to follow the theme.
5. Choose **Track parameter** to bind a Number, Knob or Fader to track gain or pan, or a Switch to mute or solo. Controls read and write base values by track ID in the current project. A missing ID shows **Unavailable** and preserves your binding.
6. Choose **+ Plug-in parameter → Choose parameter**. Expand a placed device and pick a field. The control follows the [offline adapter](adapters.md) across track moves, undo and edits by other clients. It saves the project ID, address, class and parameter source. If the project ID is temporary, choose **File → Save** to keep the ID across restarts. A missing device or changed source shows **Unavailable**. A read-only field stays disabled.

**Visible** hides or shows a panel. Turn off **Enabled** to remove it from **View** and prevent it from reopening in this workspace. You can disable all built-in panels. Double-click a custom tab to detach it and turn on **Always on top** in that window. The desktop saves the arrangement, window positions, sizes and individual pin settings locally for the next launch.

Named layouts share panel definitions. Renaming a panel preserves its ID. **Reset workspace** restores the built-in arrangement and keeps your panels available in **View**. **Delete panel → Delete from all layouts** removes that definition and its placements from local settings. Panel management leaves the project and its undo history unchanged.

## Configure mixer controls

Open **View → Manage panels → Mixer**. Choose **Arc**, **Ring** or **Minimal** for the pan knob and **Cap** or **Slim** for the gain fader. **Reset mixer controls** restores these controls and their interaction settings. In a custom panel, add **+ Knob** or **+ Fader** and choose settings separately for each control. Both also support **BPM** and **Master gain (dB)**.

- **Drag** a knob up to increase its value, or enable **Drag horizontally** and drag right. Faders follow the pointer during a drag. **Relative drag** starts at the current value and uses the desktop drag sensitivity. Double-click the knob or fader to restore the default of 0 for gain and pan or 120 BPM for tempo.
- **Click the readout** to enter a precise value. The editor selects the full value so you can type immediately. It also shows the allowed range. **Default value** fills in the reset value. Choose **Apply** to commit or **Cancel** to discard. Releasing a drag or applying a changed project value creates one undo step. Master gain is a session setting.
- **Create automation** opens the [parameter's lane in Arrangement](guide.md). Right-click a track fader, pan knob, readout or supported plug-in parameter. To return to the last confirmed change on this desktop, use **Edit → Add automation for last adjusted parameter**.
- **Automation** appears as a dot at the playhead value. The readout edits the base value. Add **+ Envelope** to a custom panel and select a track parameter for a read-only overview across project beats. It includes shared curve instances and shows the playhead position.
- **Level meter** shows two segmented bars. Set **Peak hold** to one second, three seconds or **Off**. A separate mark on each bar holds its highest level. Use **+ Level meter** to follow the master or a specific track in a custom panel.

## Time snapping

Open the grid menu in **Transport** to choose a mode and spacing in beats. The menu shows the current mode. With the default mouse settings, hold Shift to bypass time snapping temporarily. **Canvas** in the theme settings controls grid visibility independently.

- **Grid** aligns edits to the ruler. Drawing starts in the cell under the pointer.
- **Relative** moves an existing start or edge by whole grid steps. With a 0.25-beat grid, moving a note from 1.08 by one step places it at 1.33. Splits use the clip start as the reference.
- **Magnetic** snaps edits within six screen points of a grid line. The snap distance never exceeds a quarter of the grid spacing. Zoom in for finer control.
- **Continuous** lets you draw, move, resize, split and trim freely. Drag to draw a short note or a fraction of a bar. A click still gives a new note or clip a default duration.

In **Curves**, enable live **X** snapping to follow the same modes. Embedded lanes use their host ruler. Turn off **Follow timeline grid** to use custom targets in Grid and Magnetic modes. The Y switch and explicit quantization remain independent.

Desktop **Undo** and **Redo** follow the order of project edits and changes to grid spacing or snap mode, including toggling snap. For example, move a note and then change the grid. Undo once to restore the grid and again to restore the note. Temporary Shift bypass and unrelated preferences add no steps.

The desktop keeps up to 20 grid and snap changes locally. These steps leave the project revision and engine history untouched. Choosing a new grid clears redo steps on this desktop only. Switching projects or sessions, disconnecting or loading a conflicting grid setting clears the local steps.

## Navigate a view

Point at a canvas and scroll with the wheel. Use **Shift+wheel** to scroll horizontally or drag with the middle button to pan. For keyboard commands, focus the panel first. Press **Ctrl+=** to zoom in, **Ctrl+−** to zoom out or **Ctrl+0** to reset the scale. Press **F** to fit the content. In Mixer, you can still pan after fitting all the nodes. Each side has extra room equal to a quarter of the visible width or height. You can zoom out past **Fit** to leave space around it without adding beats, rows or steps. In Arrangement or Piano roll, choose **Tools → Zoom to selection** to frame a clip, notes or a range.

- **Arrangement, Piano roll, Steps and Curves.** Use **Ctrl+wheel** for time or step columns and **Ctrl+Shift+wheel** for tracks, pitches or curve values. **Ctrl+Alt+wheel** or a pinch zooms both axes around the pointer. Drag the middle of a scrollbar thumb to pan. Drag either end to zoom while keeping the opposite end fixed, or roll the wheel over the bar to zoom that axis. Double-click an end to reset that axis.
- **Mixer and Module network.** Zoom keeps the proportions of the nodes and cables. Use the **−** and **+** controls in the lower right or click the percentage to reset.
- **Source → Raw source.** **Ctrl+wheel** scales only the editor font, including highlighted syntax. The readable view and interface scale stay unchanged.

In **Settings → Keyboard & Mouse → Mouse → Zoom and pan gestures**, expand **Effective gestures** and choose a panel to check its bindings. Presets share these gestures. **Clear gestures** leaves the list empty until you add bindings or choose **Reset gestures**. Customize shortcuts separately in **Keyboard & Layers**. Each preset keeps its own shortcuts and conditions, including your changes and removals.

## Edit a clip and play it back

**Pause and silence.** Pausing holds the playhead, automation, metronome and audio clips. Sounding notes finish their remaining duration and release. Reverb and delay tails continue to decay. You can still play a MIDI keyboard. Resuming skips attacks you already heard, including notes that ended during the pause. They can play again on the next loop.

To cut the current sound without moving the playhead, click **Silence All Sounds** beside Stop. In a narrow window, open **More controls**. The Velto factory shortcut is **Ctrl+.**. The **Tools** menu also offers **Silence Current Track**, which has no default shortcut. You can rebind or clear both shortcuts in Settings and assign either action through MIDI Learn. Neither changes the project or its undo history. Silencing internal sound sends no panic to external MIDI ports. A physical output still receives the matching key release. A track cut preserves shared effects used by other tracks, so you may still hear tails already mixed into a shared bus. Use the global action to clear those too.

1. In **Arrangement**, click the first clip, `Ripple`, on **Glass Keys**. **Browser** also lets you select tracks and clips, or jump to a section by name.
2. Click anywhere on the section or bar number row of the Arrangement ruler to seek on release. Drag the triangle at the top to preview a new playhead position. To draw a loop with the current snap mode, drag across either ruler row. You can also right-click **Loop** in Transport or **More controls** and edit **From** and **To** in beats. With a clip selected, choose **Use clip** to set the range to that clip. Setting the range leaves the loop switch unchanged. Click **Loop** or press **L** to toggle looping. Press **Space** for play or pause, **Home** to stop and rewind, and **M** for the metronome.
3. In **Transport**, choose **Grid**. Values are in beats, so **1/4** divides each beat into four steps. Hold Shift while dragging to bypass snapping.
4. Press **2** for Draw. In **Piano roll** (F2), click an empty cell to insert a note, or drag across cells to choose its length. Drag a note to move it and drag its right edge to change its length. In the velocity lane, drag from empty space to enclose the tips of several stems. Drag one of those stems vertically to adjust the group. Release to commit one undo step.
   Drag the top edge of **Velocity** to resize the lane. Double-click the edge to restore automatic sizing. Click the **Velocity** label to collapse the lane or reopen it at its previous height. If the label is missing, make the panel taller and check **Settings → Appearance → Sizing**.
5. Press **1** for Select. Drag a rectangle through several notes, Shift-click to toggle individual notes, or double-click a piano key to select all notes of that pitch with the default mouse bindings. **Q** quantizes selected starts to the current grid. To quantize the whole clip, show all pitches and press **Ctrl+A** in Piano roll before **Q**. **3** selects Erase.
6. With the default bindings, **Ctrl+Z** undoes a change and **Ctrl+Shift+Z** or **Ctrl+Y** redoes it. You can rebind or remove either redo shortcut independently. Existing saved bindings stay unchanged. A drag previews locally and commits once on release. In a direct session any connected client can undo the last project edit. In a managed session undo and redo follow workspace order within your current permissions. If another editor changed pan after you moved a note in the shared workspace, the next project undo reverses the pan adjustment. Save separately to publish the result.

**Check what changed.** After a project undo or redo, the notification and **Messages** describe the confirmed edit, including targets or beats when available. When you undo or redo a local grid or snap change, the message shows the old and new values once the saved settings match. If saving fails, Velto restores the saved grid and clears those local steps. When the undo stack is empty, each press of your Undo shortcut adds **No history available.** to **Messages** and shows a bubble if notifications are on. Velto suppresses duplicate replies at the same revision.

**Reset the loop or clear the selection.** Drag either end of the band below the Arrangement ruler to adjust that boundary. Drag the middle to move the range without changing its length. Double-click the band to reset the range to the whole song without seeking, changing the selection or switching looping on or off. **Reset loop range** in the ruler menu and **Entire song** in the Loop menu do the same. To clear a selected clip or the current Arrangement range and keep the track and loop, right-click the ruler and choose **Deselect clip**. A loop range alone leaves that command disabled. You can bind the two ruler actions separately.

**Target notes in Piano roll.** With no selection, point at a note to target it for Copy or Delete. Moving away releases the target. Hovering, clicking a note or dragging it alone leaves no selection highlight. Drag a box or use **Ctrl+A** to highlight notes and their velocity stems. Moving over another note keeps the group selected. With **Select**, a plain click in an empty cell first clears selected notes without seeking or drawing, even if the preset normally draws on one click.

With the default bindings, select notes and press **Ctrl+X** to move a phrase. Use **Ctrl+C** to leave the originals in place. Open the target MIDI clip and choose the **Select** tool. Once the selection is clear, click empty space to position the playhead and press **Ctrl+V**. To paste at the start of a time selection, keep the range and paste directly. Leave room for the entire phrase. The **Edit** menu and the piano roll context menu offer the same actions. The [note clipboard](guide.md) stays inside Velto, including in detached windows.

Press a piano key to audition the selected clip's track instrument, including an authorized instrument plug-in. Slide across the keys to change pitch. Releasing the pointer, leaving the keys, changing tracks or losing window focus ends the note. Every key uses velocity 100 across its width. Turn on **Settings → Keyboard & Mouse → Mouse → Audition note edits** to hear notes at their own velocity while drawing, moving, resizing or editing them. Auditions stay out of the project, undo history and MIDI takes.

In **Settings → Appearance → Canvas → Piano roll keys**, choose **Realistic**, **Flat** or **Minimal**. Adjust the keyboard width, corner radius, key colors and black key length (60% by default). Press the exposed end of a white key beside a black key to hear the white key's pitch. Visible pitches keep equal-height grid rows. Velto stores these preferences in `desktop.theme.canvas.piano_keys` without changing the project or undo history.

Right-click the piano roll and open **Piano roll scale**, or go to **Settings → Appearance → Piano roll scale**. Changing these preferences never transposes existing notes.

- **Note names** shows all keys, roots in every octave, white keys (default) or no labels. Choose sharps, flats, numbered notation or custom names for the 12 pitch classes. In numbered notation the root in octave 4 is 1. Each apostrophe raises it an octave and each comma lowers it an octave.
- **Root** and **Scale mode** select the key. Choose **Custom** to toggle semitones relative to the root. **Out of scale** keeps all rows (default), dims pitches outside the scale or hides them and closes the gaps in both the keyboard and grid. Folded notes and velocity stems reappear when you restore the rows. Keys marked as keyswitches stay available.
- **Pitch input** defaults to **Free pitch**. **Snap to scale** uses the nearest scale tone when drawing a note, dragging it vertically or entering its pitch in the Inspector. Ties go to the lower pitch. Direct keyswitch input keeps its MIDI number. Horizontal edits and changes to length or velocity preserve the pitch. Dragging a group in a folded scale moves each note by the same number of visible rows. Undo once to restore the entire group.

`Ripple` plays a two-bar pattern twice. Editing a note through the piano roll or step editor targets the displayed occurrence. The engine gives the clip its own pattern when needed, so another placement such as `Coda` keeps its notes. To change all references together, edit the shared pattern in **Source** before detaching it.

## Find clips in Session View

Open **View → Session View**. Each track shows its active clips in their existing order. Click a track header or a clip to select it in Arrangement. A cell identifies a particular placement, even when several clips share one pattern. Empty cells do nothing. Selecting a cell never launches playback or creates a copy.

Dock the matrix directly beside Arrangement with both top and bottom edges aligned. By default each track occupies one row. The rows follow Arrangement as you scroll vertically, resize tracks, reorder them or expand automation lanes. Stack the panels with matching left and right edges to see one track per column. Other layouts, including floating windows, also start in columns.

Open **Direction** to set each of the three defaults independently. **Fix rows** or **Fix columns** keeps one orientation across layouts. **Automatic** resumes the saved choices. Choose **Apply** to save them on this desktop or **Cancel** to leave them unchanged. During a docking preview the matrix keeps its previous orientation.

## Edit and exchange a score

Open **View → Score** and choose a MIDI clip under **Score part**. Select a bar and a clef. Drag a note vertically to change its pitch on release, or select it to set its MIDI pitch, length and velocity. To add a note, choose **Insert note**, set its value and velocity, then click a line or space. The note must fit inside the clip. Each edit affects the displayed occurrence, just as in Piano roll. Undo restores the previous state.

- **Import MusicXML** accepts a local, uncompressed UTF-8 `score-partwise` file with a `.musicxml` or `.xml` extension, up to 4 MiB. Save or discard any Source draft first. Choose **Preview import** and check the parts, notes, bars, pitch range and meters. **Replace arrangement** replaces the whole arrangement in one undo step. A changed file or project requires a fresh preview. If runtime history cannot keep the old arrangement, Velto refuses the replacement. Check both the step and byte limits.
- **Export MusicXML** writes all active MIDI parts to a new file. Exchange preserves concert pitches, lengths, velocities, meter changes and the initial tempo. Expand repeats and octave shifts before importing. Media, mix settings, later tempo changes and detailed engraving are outside this exchange.
- **Print preview** shows one bar of a part. Choose one MIDI track or all parts. **Save print file** writes every bar of the chosen parts to a new local HTML file with vector notation. **Open print file** opens the saved file. Choose **Print / Save as PDF** there or cancel in the system dialog. Saving the file sends nothing to a printer.

Relative paths start in the project folder. Both exports leave existing files untouched. In a managed session, file operations require a verified desktop with project-wide file access. Replacement also requires edit and structure permissions. You can bind `velto.session_view` and `velto.score` to show the panels. Neither action opens a file.

## Arrange, sequence and mix

| Panel | Controls |
| --- | --- |
| Arrangement | **Ctrl+T** adds a track. You can also right-click empty space in the track list above the first track or below the last and choose **Add track**. Draw in an empty lane to add a clip, or double-click empty space with Select. Drag a clip across tracks to move it, Ctrl-drag to copy, or drag its right edge to resize on the beat grid. Right-click inside a clip to split it or trim either end at the snapped position. Hold Shift to bypass snapping with the default gestures. |
| Curves → Track points | Click a track name in Mixer. Under **Automation** in the Mixer toolbar, choose **Gain curve** or **Pan curve** to focus Curves, even when detached. If the buttons are disabled, enable Curves in **View → Manage panels**. You can edit track points without creating a shared curve. Use **Add point at playhead** or the configured `automation.add_point` gesture. Select a point to edit its beat, value or interpolation (linear or hold), or delete it. **Read** shows the effective value and source. In shaded regions a shared curve takes priority. Open **Shared curves** to edit that layer. **Write** changes only the track points. Release the fader to commit one undo step with up to 64 sampled beat positions. |
| Inspector | Edit the selected track's name, color and sound, or duplicate or delete the track. Adjust a MIDI clip's start, length in bars or beats and transposition. Box-select a note in Piano roll to edit pitch, velocity, start or length. |
| Mixer → Sends and inserts | Open this on the source node and check the track name and ID. Under **Add send**, choose a track for a parallel mix or an insert for a sidechain. Adjust the level and choose pre-fader, post-fader or an available auxiliary output. Use **Add insert** for an empty slot. Set latency in frames and move empty slots with **Earlier** or **Later**. See the [guide](guide.md) for delay compensation. |
| Steps (F4) | Choose a project bar covered by the clip, steps per beat and lowest MIDI key for the 12 rows. The first and last pages stop at the clip edges. Click a pad to add or remove a note. Right-click for an accent. Drag horizontally from an empty pad to fill gaps or from an occupied pad to clear on-grid notes in that row. Release to commit one undo step. A dot marks an off-grid onset that toggling the pad preserves. |
| Mixer (F3) | Drag a track, bus or Master by its title. Expand the node and zoom in to reach the controls. Drag the pan knob or gain fader. Double-click either to reset it to zero. The master fader affects playback and files exported through the master. |
| Source (F5) | The default **Readable view** lists devices in track and slot order, including bypass status and shared parts. It uses the last valid project and cached names, without scanning or loading plug-ins. Use **Device source** on a device row to jump to its declaration. When the local name is missing or ambiguous, a valid adjacent comment can supply a name alongside a warning. Open **Technical details** to copy identifiers or jump to a saved state. **Add plug-in comment** requires a clean draft, a ready catalog, a matching pinned device and no valid comment yet. |
| Actions (F6) | Choose an engine operation, edit its JSON arguments and click **Run**. **Load current values** replaces the arguments with a fresh template. The other columns show the schema and response. |

### Select across tracks

With **Select**, drag from any blank area of the Arrangement grid, including the margins and corners. You can also Alt-drag from inside a clip. A box entirely in the margins selects nothing. In both Arrangement and Piano roll, the edges of the box follow the pointer in either direction without snapping, even within a single grid step. Drawing and moving still use the snap mode.

In **Arrangement**, use **Select** to drag a box from empty space. Hold **Alt** to start over a clip. The box disappears when you release the mouse. Each clip it overlapped stays highlighted, even if only part of the clip was inside. Touching an edge alone does not select a clip. **Shift**-drag another box to add clips or **Shift**-click a clip to toggle it.

Drag the body of any highlighted clip to move the group. The clip you grab snaps to the grid. The others keep their offsets in beats and tracks. The group stops at the project boundaries. Hold **Ctrl** (**Command** on macOS) while dragging to copy the group. Undo reverses the whole move or copy in one step. Dragging an edge still edits only that clip.

For note edits, the box selects notes that overlap its beat range on the selected tracks. Delete and transpose affect the complete notes, including sustained notes that cross an edge. Duplication shifts them by the range width within each original clip. A change that would exceed any clip boundary fails for the entire selection. Each edit takes one undo step. The arrangement range clears on a new project revision.

In the arrangement or piano roll, **Ctrl+D** duplicates the selection, **Delete** removes it and the up and down arrows transpose by semitones. The piano roll follows selected notes by ID when edits change their order. Deleted notes drop out of the selection.

### Connect tracks and build a chain

In **Mixer**, drag a box from empty space, then drag a selected title to move several nodes together. Positions and collapsed states stay in the desktop layout for this project. Moving nodes leaves track order, wiring and project history unchanged. Use **Fit all** to find a missing node.

Choose **Add bus** (under **…** when narrow). Drag the round output of **Low Kick** to the bus's round input to change its main output. Drag the square **+** on **Soft Hats** to the same input for a parallel send, or to a diamond insert input for a sidechain. Both sends keep the main output and start at 0 dB post-fader. Click a send cable to adjust it. Release over blank space to cancel a connection. Velto blocks feedback paths. Each accepted wiring change takes one undo step.

If a diamond offers several inputs, choose the insert and bus. VST2, VST3, CLAP and Audio Units use bus 0 for the main path. On a four-input VST2 device, sidechain 1 feeds channels 3 and 4. For more than four auxiliary buses, **Bus number** starts at the last one. Set the number, then click the matching entry to connect it. The same selector works for auxiliary outputs in **Sends and inserts**.

The canvas omits shared instruments from sidechain targets. Empty inserts offer only input 1. **Offline input** reserves a connection. For a stopped device, the selector can use a successful VST2 scan matching the format, fingerprint and class ID. With an unknown layout, Velto keeps existing routes and offers no new auxiliary buses. Start the [plug-in](plugin-host.md) to check its layout. Changing the set of connected buses stops the affected group. Start it again to use the new wiring.

**Mixer** shows main outputs, parallel sends and sidechains together.

Open **Mixer → Chains** (**FX** when narrow) to edit a track's [module network](mixer-network.md). With no cable selected, choose **Add in series** to append an effect. Select a connected effect and choose **Add in parallel** to create a branch. Use **Preview changes** to check the tracks, inserts and sends. **Apply** submits the draft as one project edit.

### Edit a Source draft

In **Source → Raw source**, hover over a keyword to see its syntax or over an unambiguous reference to find its declaration line. With no text selected, place the caret after a prefix or in an empty field and open **Complete**. Choose a keyword or a matching ID from the draft. For example, after the position in a `clip` declaration, choose a pattern ID. Accepting a suggestion makes one undoable text edit in the draft.

After you pause typing, click the first reported error to select its location. For drafts over 256 KiB, highlighting, hover help, completion and live diagnostics pause. Use **Validate** to check the draft manually. Set colors for keywords, identifiers, numbers and pitches, quoted text and comments in **Settings → Appearance → Source syntax**.

**Save project** applies the text at its starting revision. In a managed session this updates the active workspace. Other participants sharing that workspace can now see the edit. Use **File → Save** separately to write the package. If the revision changed, copy your edits before discarding the local text and merging into the new version.

## Add or replace an instrument or effect

Open **Settings → Plug-ins → Plug-in search folders**. Check the folders you want. On Windows, choose **Add folder**, select VST (VST2), VST3 or CLAP and pick a folder. **Save folders** applies folder changes and refreshes the catalog. Windows x64 restores the saved list on startup. To check for changes in the background, turn on **Check for plug-in changes at startup** and choose **Save folders**. The default is off. Saving this setting alone does not start a search. **Discover plug-ins** saves pending changes and [discovers processors](plugin-discovery.md). Clearing every checkbox disables folder searches. The macOS registry remains separate.

On macOS arm64, use **Discover plug-ins** without explicit launch folders to find [Audio Units](audio-units.md). In **Pending scan**, check the registration and choose **Scan** only if you trust the plug-in. Scanning runs code. Once the scan succeeds, place the instrument or effect and use its generic parameter controls. Windows keeps existing Audio Units offline.

Expand **Browser → Plug-ins** and search by name, vendor, format, path or class ID. **Refresh list** reads the current catalog. If the project or list changes during placement, check the track and choose the plug-in again.

The Browser, track and mixer slots, Inspector and module network show each [grouped product](plugin-discovery.md) once without a format label. Under **Settings → Plug-ins → Format priority**, choose which available format to use first. The default is VST3, CLAP, VST2, followed on macOS arm64 by AUv3 and AUv2. Choose the format for a numbered position to move it there. Earlier three-format preferences keep their order. Search can match another format in the same group without overriding this order. A shared name alone leaves the entries separate.

To link matching versions yourself, open **Settings → Plug-ins → Group plug-in formats**. Check the product, vendor and role, select one class per format for at least two formats, then click **Link selected formats**. **Remove mapping** removes a manual link. Grouping changes new choices only. Existing devices retain their format.

- **Instrument.** Choose a source track with no media clips or incoming audio. In the Arrangement track header, click **Instrument** beside **M** and **S** and choose a plug-in, or drag an instrument from Browser onto that button. It goes before the effects. To replace an instrument, click its name or drop another instrument on it. Once a running VST2 instrument reports an audio input, you can add media or route audio to it.
- **Effect.** In Mixer, choose a plug-in under **Add effect** on the track's channel or drop an effect there to append it. Click an effect's name or drop another effect on it to replace it. Open the numbered menu for **Bypass** or **Remove effect…**. Removal also deletes the insert. Disconnect its sidechains and auxiliary sends in **Mixer → Sends and inserts** first.
- **Double-click in Browser** to place an instrument or append an effect on the selected track. You cannot drag entries under **Unknown plug-in type**. Double-click one, choose **Place as instrument** or **Append as effect** and confirm the choice. You can also choose an unknown type from either slot menu.
- **Check the first insert** if its type is unknown. To keep it as an effect, choose **Insert instrument before it** when adding an instrument. To manage it in Mixer, open **1?** and choose **Treat as effect**.

Before confirming a replacement from the catalog in Browser, a track header, Mixer or Inspector, check the track and instance ID. The new instance keeps the slot and routing but starts without the old state or key map. Each placement takes one [undo step](plugin-history.md).

**Only start plug-ins you trust.** On Windows x64, double-click an occupied instrument or effect button or a device name in Inspector to open or focus its [plug-in wrapper](plugin-wrapper.md). This factory `plugin.open_editor` gesture can start a stopped device. By default, placing a plug-in with a verified fingerprint from the local catalog requests startup and opens its editor. Change these options in **Settings → Plug-ins**.

Drag the loading window by its title to position the floating wrapper. Closing it cancels only the opening request. Placement and background startup can still finish.

In **Native**, Windows sends input directly to the visible part of the plug-in window. Moving or resizing the wrapper can show a read-only preview. Wait for the controls to return before editing. Drag an edge to resize the viewport and use the scrollbars to reach hidden controls. Verified zoom support enables the percentage menu and, on floating wrappers, corner dragging. If placement fails, try **External**.

**Presets → Save plug-in state** is available only for a running plug-in with `can_save_state: true`. Use it for VST2, CLAP and Audio Unit edits and for VST3 edits that the plug-in does not report. Check that the new state appears in [project history](plugin-history.md) before stopping the host. Save the package separately.

In **Inspector → Plug-in devices**, choose **Add plug-in**. For catalog entries, an instrument goes first on an eligible source track and a new effect goes last. If an instrument already occupies the first slot, review the proposed replacement. For an unknown type, choose **Use as instrument** or **Use as effect**. To create an entry without starting a plug-in, expand **Offline placeholder**, select the format, enter the class ID and choose **Use placeholder**.

To replace a specific device, choose **Replace plug-in** on that device. Use **Earlier** and **Later** to change the order. For a shared instrument, the part tracks refer to one instance. Before replacing it, select the device track, expand **Instrument parts**, choose **Clear parts** and then **Remove all parts**.

Check Inspector for a missing or changed module, a startup error or a failed [host group](plugin-host.md). A missing or incompatible `velto_vst3.dll` affects VST3 hosting only. If a running group fails, Velto keeps its delay, passes dry audio through effects and silences instruments and auxiliary outputs. Use **Restart group…** when a verified checkpoint is available or **Stop group** to clear the fallback.

## Arrange media and reconnect files

1. Select a track and set the playhead. In **Browser → Media**, choose **New reference** and enter the path to a WAV or AIFF file in an authorized folder. Leave **Unknown length** to use the file duration or enter the source length in seconds or frames with a sample rate. Click **Add at playhead** to import and prepare a copy. The placement stops at the file end, the declared limit or the project end, whichever comes first. To reuse a reference, select it and click **Place at playhead**.
2. Drag the body to move a placement across tracks. Drag either edge to trim or extend it within the source and project. Use **Split here** in the context menu to cut at the grid. The left piece keeps its ID. Both pieces still refer to the same file.
3. In **Inspector → Media clip**, choose an edit and click **Apply**. **Move**, **Copy clip**, **Trim** and **Split** use zero-based project beats. **Slip** sets the absolute source start in seconds while keeping the placement and length fixed. **Duration (s)** measures the source interval. For a single clip with a declared frame count, **Slip (frames)** and **Duration (frames)** use the source sample rate. **Reverse** swaps which source edge plays first.
4. Set **Clip gain** from −90 to +12 dB. **Fade in** and **Fade out** each take a length in seconds and a shape. For **Crossfade**, pick a partially overlapping placement on the same track. The overlap determines both fade lengths. The default shape is **Equal power**.
5. In **Gain envelope**, add points at distinct seconds from the clip start. **Linear** ramps to the next point and **Hold value** keeps the current level. Trimming hides points outside the window. Extending brings them back. **Clear** removes all points, including hidden ones.
6. Drag a rectangle across placements to edit them together. The media controls skip MIDI notes. A move or copy shifts the group by the change to the first start. **Preview** checks the batch without writing. Review the affected IDs and values, then **Apply** for one undo step or **Cancel** to discard. Changing the draft or selection invalidates the preview. An error leaves the project unchanged.
7. Click **Check files** to see unavailable references in the list. Choose one in Browser or select a single placement and click **Relink…** in Inspector. Change the path and click **Relink all uses**. This updates every placement of that source in one undo step. Check the new file separately. Removing the last placement leaves the reference available for reuse or removal. These edits leave the original files untouched.

### Prepare a source for this session

For external files, specify the directory you authorize with `--media-dir` when starting the engine or with `-MediaDir` in the Windows launcher. In **Browser → Media** or **Inspector → Media clip**, check the saved path and click **Prepare** beside **Not loaded**. **Prepared** applies to every placement of that source in this engine session. **Unload** releases it. Neither action changes the project revision or undo history. **Check files** only checks availability. Relinking a file grants no directory access.

In Arrangement, zoom or scroll to inspect the [source waveform](guide.md) under the clip name. It follows cuts and timing edits. Fade lines and envelope points sit over the original peaks. **Not loaded** means the source still needs **Prepare**. In **Settings → Appearance → Canvas**, set **Waveform color** (`canvas.waveform_color`) or leave it unchecked to follow the panel accent. A fixed logarithmic display scale makes quiet peaks visible without changing gain. Scrolling past a loud transient leaves the height of a given peak unchanged.

For an [eligible track](hosted-freeze.md), choose **Freeze track** in Inspector. In a direct session Velto saves all pending package edits and the generated WAV together. In a managed session, commit your draft separately. The package includes the WAV even in symbolic link mode. Velto prepares the active freeze automatically on completion and reopening. **Thaw track** restores the original placements. Save the package after thawing, undo or redo. The clip and export queue use the track name followed by **(Frozen)**. Duplicate names get short numbers. Track exports suggest editable filenames. Renaming the track leaves the protected package member intact.

Select a media clip to edit [pitch, stretch and Warp](media-stretch.md) independently, even when the source is offline. Check source availability and preparation before previewing or exporting. An ARA binding still limits time mapping and automation while bypassed. When enabled it requires a matching approved endpoint.

When the clip parameter list includes **Pitch**, **Stretch ratio** or **Warp anchors**, Inspector offers those edits too. Pitch accepts −48 to +48 semitones. Stretch sets output length divided by source length, from 1/16 to 16 for each segment. Arrangement shows the output length. For an anchor, enter the local and source times in seconds. Both increase from the playback start even in reverse. You can instead enter a **Project beat** or an **Absolute source frame** at the declared source rate. Select an anchor inside the clip by ID to move or delete it. Extending the clip can reveal anchors hidden by a trim.

## Edit automation under a track in Arrangement

1. Click **+** in a track header and choose gain, pan, an available plug-in parameter or an existing target. Each lane shows the track name, parameter and unit. Zoom in vertically if the buttons are hidden. Click **A** to expand or collapse the track's lanes, or **×** to hide one. Visibility lasts for this session. Hiding a lane keeps its data.
2. With **Select points**, double-click to add a point, drag a point to change its beat and value, drag a segment to bend it, or drag from empty space to select several points. Select one point and open **Points** for precise beat and value entry. The same menu lets you copy, specify a paste beat or delete selected points. The pasted range must fit inside the destination instance.
3. Click the current tool name to switch to **Pencil**, **Line**, **Bézier** or another drawing tool. Arrangement remembers its own tool. Piano roll and the separate Curves panel share a tool selection.
4. If several instances use the same source, choose **Points → Make independent** to edit this instance alone. **Edit shared source** changes all linked instances. To adjust bindings and mappings, choose **Points → Open in Curves** for the instance ID and beat range you want.

## Draw and edit shared curves

Open **View → Curves** for a separate panel with its own **Zoom → Fit instance**, docking, pinning and saved layouts. Click **Curves** to the left of the Piano roll ruler to show embedded lanes. They follow the piano roll timeline and add the clip start to display project beats.

1. Choose **+ Target**, a track and a parameter. Set the start and duration in project beats. **New source** creates a shape and binds it in one step. Choose an existing source to link another target. **Binding** changes the mapping or placement. Reverse the two native endpoints to invert a mapping. **Edit → Make independent** copies the source for this instance.
2. Check the instances to display under **Lanes**. Click a name to focus it. **Overlay** stacks the shapes on one normalized scale. **Focused only** edits one source. **Edit together** draws into the checked sources with each target's own mapping. Linked instances share one edit, using the focused mapping first.
3. Use **Pencil** for freehand strokes, **Line** or **Bézier** for two endpoints and **Steps brush** for held values. Use **Select points** to drag a Bézier handle, move a point or draw a selection box from empty space. Drag a selected point to move the group. The first point stays at source beat zero. **Eraser** removes other points and **Smooth brush** blends interior values with their neighbors.
4. **Pick value** samples the shape. Under **Edit**, apply the picked value to selected points or preview a transform. Time scales around the first selected point. Vertical scale uses the normalized midpoint and vertical shift uses a fraction of the mapped range. Review the preview before choosing **Apply** or **Cancel**.
5. Set line and point sizes, color, default lane height and brush behavior in **Style**. Drag a lane's bottom edge to resize just that instance, including individual MIDI CC lanes. Double-click the edge to restore automatic sizing. **Overlay** uses the focused instance's height. At zero pencil spacing, the editor records every pointer movement it receives, even several in one frame. With positive spacing, it skips movements closer together than the specified number of screen points. It always includes the release position. A stroke over 20,000 samples or a project over the [point limit](guide.md) fails as a whole.
6. For **Pencil** and **Steps brush**, adjust **Style → Pressure mix** if the device reports pressure. Zero (the default) uses pointer height and one uses pressure alone. If pressure drops out, its weight halves at each new sample until it returns. A mouse always uses pointer height. This preference is stored in `desktop.curves.pressure`.

**Grid** separates live X and Y snapping from the two switches for **Quantize points**. Each pair supports neither axis, timing only, values only or both. X uses beats, note durations, milliseconds, note edges or sections. Y uses native steps, levels, a comma-separated list or pitch bend semitones. Discrete targets round in native units. Choose a same-beat rule and check the conflict count. Velto rejects a move onto an unselected point.

- **Quantize points** moves existing points. With no selection it uses all points in the edit scope.
- **Resample** reads the curve at a fixed interval between the selected endpoints, including held and Bézier segments. Select a contiguous range or the whole shape. The interval and offset apply independently of the two axis switches.
- **Make staircase** changes outgoing interpolation to hold without inserting samples. See [quantization previews](quantize.md) for grid units and collision rules.

A stroke previews locally and sends one revision-checked `edit_curves` on release. A confirmed preview also makes one request. Undo reverses the entire change, including edits to several targets. Losing focus during a stroke, cancelling it or receiving a newer revision discards the pending stroke. Configure the cancel action and other curve commands in **Settings → Keyboard & Mouse → Keyboard & Layers** with `panel == curves`. The desktop stores these bindings separately from the project.

### Import a curve or save a brush

Choose **Import / export** in the curve toolbar. Paste text or enter a file path, then choose SVG, CSV, JSON, TXT or a brush preset. **Fit to clip** uses the selected clip's start and length. Leave stretching off to keep the original speed. Set horizontal and vertical quantization separately in **Shape and quantization**.

For **PNG**, enter a local file path and adjust **Minimum alpha**. On a solid background, enable **Match color**, pick the line color and adjust **Color tolerance**. Keep **All contours** or select **Largest contour**. Use **Upper** or **Lower** for one edge, **Split** for separate runs, or **Path progress** to follow the perimeter.

Choose **Add target** for each placement. The first path is 0. Repeat that index to share a shape across lanes. For example, set CC1 to a range of 20 to 110 and CC11 to a range of 45 to 125. A descending range inverts just that lane. With no targets, the import adds reusable sources only.

**Preview import** shows the paths, collisions, errors and a graph for each mapped target. Hover over a target graph to read the project beat and native value. **Edit input** returns to the draft. **Apply** sends the entire preview as one edit. If the project changes, preview again. Cancel discards the proposal. To save a brush before applying, expand **Export curve**, choose the preview and **Brush preset**, and supply a new file ending in `.velto-curve`. **Export text → Copy result** works without a file. Exports do not change project history. See [curve import and export](curve-io.md) for format limits.

## Find, reuse and protect resources

Open **View → Resource Manager**. You can dock, split, detach or pin it like other panels. To assign a shortcut, look for `velto.resources` in keyboard settings.

1. **Users** counts current instances. Click **Find Users** to see instance IDs and source locations. Click a track and clip pair to select that placement, or a track and plugin slot to select its track. Insert positions start at 1 here. Bypassed and unplaced states still count. **Show Unused** lists resources with zero current users, including protected ones. History and backups do not add to this count.
2. Toggle **Protected** to keep an unused resource or clear its protection. This changes the [project resource pool](guide.md) without adding an undo step. Clearing protection leaves the resource in place.
3. Choose **Reuse…** to place a pattern or media clip on a track at a zero-based beat, or enter a new instance ID for an offline plugin placeholder. For a retained media reference or curve source, **Restore definition** restores its ID without adding an instance. To reuse a recording after a relink, remove the current placements and definition first, then choose **Recorded take** by frame count and sample rate. Reuse takes one undo step.
4. **Purge Unused Data…** previews the entire project, regardless of the current page or filter. Turn on **Recursive** for a new preview including dependencies. Expand rows to check history, backups and shared dependencies. **Reclaimable** shows the engine's estimate in bytes. Shared data can remain on disk even when a resource disappears. External originals stay untouched.
5. Review candidates and skipped resources before clicking **Confirm purge**. Purging cannot be undone. **Force · include history** starts off and requires separate acceptance of the listed undo and redo losses. A changed project, an error or a new preview clears that acceptance. **Cancel** leaves the project untouched.

## Manage files and preferences

Use **File** to create or open a `.veltopack` or revisit recent projects. New projects open in separate sessions. Opening an active project focuses its session. Relative paths start beside the current package.

Before saving, apply or discard any local **Source** draft. To use the shortcuts, move focus out of text fields and the terminal.

| File command | What happens |
| --- | --- |
| **Save** (**Ctrl+S**) | Writes the entire active workspace directly to the original package. Managed sessions require `edit` and `save`. Owners have save permission by default. Editors need an explicit `save` grant. The first successful save makes a temporary project ID permanent, even with no other changes. Saving preserves undo and redo without adding a step. |
| **Save As…** (**Ctrl+Shift+S**) | Choose an unused `.veltopack` path, click **Preview**, then **Save and open**. Velto creates an independent project with a new ID and empty history, opens it in a separate window and brings it to the front. The original stays open with its pending changes. |
| **Save a copy…** (no factory shortcut) | Choose a new path, click **Preview**, then **Save a copy**. The copy also gets a new ID and empty history. You stay in the original project. |

Check **Messages** for confirmation. If a save fails, review the error before retrying. If the package was created but Velto could not confirm opening or focusing the new window, check **Settings → Sessions** first. The original window still edits the original package.

- To share media with either new package, choose **Direct copy** and review the files, including unused and protected versions. **File → Collect project** exports a folder for inspection and archiving. Open the `.veltopack` in Velto. See the [package guide](project-packages.md) for permissions and limits.
- Choose **File → Save as template** to save a snapshot. Choose **File → New from template**, select a name, enter an unused `.veltopack` path and click **Create project**. Template and backup snapshots omit media bytes. For projects with active or retained media, use **Save a copy…**.
- After a crash, choose **File → Recover backup** to [save a recovered copy](guide.md) under a new name. The current project stays open. Change the interval and number of copies in **Settings → Backups and History → Automatic backups**, then click **Apply backup settings**.
- In **Import MIDI**, choose **Add controls only** to add curves at the playhead on the selected track. **Replace arrangement** imports notes, controls and timing together. Either edit takes one undo. **Export MIDI** writes all three.
- **Export audio** opens the [export queue](guide.md). Choose the full mix or select tracks and buses. Choose an [export format](export-formats.md) and, for WAV, AIFF or FLAC, the bit depth. Set the sample rate, folder, names, beat range and signal path, then click **Add to queue**. Reopen this window to check paths and progress, cancel a job or retry a failure under a new name.
- Open **Settings → Appearance** to customize the theme.
- **Settings → Workspace and Toolbar** lets you add, remove and reorder actions. **Settings → Keyboard & Mouse → Mouse** controls zoom direction, right-click erase, mouse actions, Shift snap bypass and drag sensitivity.
- Desktop preferences save outside the project and its undo history. **Settings → General** switches the interface language. Engine diagnostics, command names and operation descriptions stay in English.

## Mouse actions

With the factory bindings and Select, double-click a MIDI clip to select it and open Piano roll. Double-click a media clip to reveal its editor in Inspector. If the panel is detached, Velto focuses its window. Double-click an empty lane or an empty area of the piano roll to draw at the pointer. Double-click a track name to rename it, a knob or fader to reset it, or empty space in **Curves → Track points** to add a point at that beat and value.

In **Settings → Keyboard & Mouse → Mouse**, edit the gesture, command and `when` condition. **Add binding** starts with a target's factory row. Choose a desktop action or a trusted action and keep the `mouseTarget` condition to restrict it to that object. Scripts receive the window, `ui.mouseTarget` and `ui.mouse` hit details. Their own conditions and permissions still apply.

Use `left`, `double_left`, `right` or `double_right`, optionally with `ctrl+`, `alt+` and `shift+`. For the same target and modifiers, the eligible row with the highest priority determines how Velto handles single and double clicks. Later rows win ties. The first click can still select an object. Dragging and text editing do not trigger click bindings. If right-clicking a note runs an action, hold an unbound modifier while right-clicking to open the menu. Remove individual rows or use **Clear mouse bindings** to remove them all. **Reset mouse bindings** restores the factory list.

While a menu is open, right-click another target to switch menus. For example, while **Add clip** is visible over an empty lane, right-click the ruler to see **Reset loop range**. The same gesture works between targets in the piano roll and between docked tabs. A matching mouse binding takes priority.

In **Settings → Keyboard & Mouse → Mouse**, set **Dragging notes** and **Dragging clips** separately. **Show starting position** is on by default. It outlines the originals and shows the starting beat. **Show guides** is off by default. Turn it on to see lines and beat values at the proposed start and end. For a group of notes, each original gets an outline and the beat readout follows the note you grabbed. Notes use beats within the clip and clips use project beats. These switches work independently of **Appearance → Canvas → Drag guides and values**.

## Customize the theme

Changes preview immediately and save with the desktop. **Graphite**, **Paper** and **High contrast** change the base palette and keep your sizes and overrides. **Reset theme** restores all appearance defaults, including 100% interface zoom. It leaves layouts, shortcuts, script permissions and project history alone.

1. In **Palette**, select a color swatch to edit it. **Interface zoom** scales the desktop from 75% to 200% without changing timeline zoom. **Interface animations** (`desktop.theme.interface_animations`) is on by default. Turn it off to show track and panel positions immediately, skip control and scrolling transitions and stop cursor blinking. Insertion markers, drop targets and cancellation rules stay the same.
2. In **Type**, change the base font size or set individual sizes for titles, parameters, values, units, timecodes and icons. Values default to monospace. The desktop uses an installed Chinese font for characters missing from its bundled fonts.
3. In **Sizing**, adjust spacing, corners, stroke width, shadow blur, track and key heights, the velocity lane and mixer dimensions. Sizes are in logical points before interface zoom.
4. In **Canvas**, choose the grid detail and adjust gaps between clips, notes, pads and mixer channels. Set the velocity lane height, stem width and pad height. Dense grid lines disappear as you zoom out. Ruler labels and snapping stay independent of grid visibility. Embedded curve lanes follow the timeline above them. **Drag guides and values** controls feedback such as the selection count, track positions during reordering, velocity and curve values. A shaded band marks the span of a curve stroke.
5. In **States**, edit hover, pressed, selected, focus and error colors or disabled opacity. **Mute** and **Solo** set the active button colors in both Arrangement and Mixer. In **Components**, customize controls, tabs or the timecode. Check a property to override it or edit its swatch or slider directly. Uncheck it to follow the theme again.
6. In **Panels**, select a built-in or custom panel. Its text and corner overrides take precedence over component values inside that panel. The same settings follow the panel when detached. **Reset panel style** clears only the selected panel's overrides.

The compact **Cursors** toolbar has 11 thin-line shapes. The default size is 18 logical points. Velto keeps your existing sizes and custom designs. Choose a size from 16 to 48 logical points and an opacity from 20% to 100%. You can also set a color. Clear **Cursor color** to follow the text color. Hover over a sample to try it and click to edit it. In **Edit cursor shape**, click the grid to set the hotspot, the point that lands on the target. Drag to add a line. Check **Replace shape on next drag** to start a new design. **Reset this cursor** restores its shape and hotspot. **Reset cursors** restores the whole set.

Velto uses your cursors across built-in and custom panels, including tabs, toolbars and empty space in docked and detached windows. Hover over a note edge to see stretch, drag a velocity stem to see vertical arrows, or hover over **Split here** to see scissors. Horizontal panel dividers and vertical faders use the velocity cursor. Vertical dividers between side-by-side panels use the stretch cursor throughout the drag, including when the pointer leaves the divider.

Draggable numbers use stretch even at their limits. Dragging a floating panel by its title bar shows the move cursor. Resizing a floating panel uses stretch for width, velocity for height and a diagonal stretch cursor at corners. While dragging a cable, the cursor shows copy over a valid input, forbidden over a blocked input and move over empty space.

Text entry, IME input and native window frames keep the system pointer. Move out of a text field to see the panel cursor again, even if the field still has keyboard focus. Turn off **Velto cursors** to use system pointers throughout.

Velto stores custom artwork with the theme under `desktop.theme.cursor.assets`. Use a tool name such as `pencil` and a `hotspot` pair. Omit `lines` to move the hotspot while keeping the built-in artwork. For your own shape, supply 1 to 64 lines of the form `[x1,y1,x2,y2]`. Custom coordinates still use integers from 0 to 24 measured from the top left. Invalid shapes fall back to the built-in design. No external files are needed.

Use **JSON → Copy theme JSON** to export the theme. To replace it, paste a theme object and choose **Apply JSON**. Missing fields use defaults. Invalid JSON leaves the active theme intact. Older flat themes still work. For example, this theme changes the base font, highlights focused controls and rounds corners only in the mixer.

```json
{
  "font": 14,
  "semantic": {"focus": [92, 190, 223, 255]},
  "panel_overrides": {"mixer": {"radius": 8}}
}
```

The [local settings API](guide.md) stores this object under `desktop.theme`. Read the complete desktop before replacing it. The optional `typography`, `semantic`, `components`, `canvas` and `panel_overrides` fields store overrides. Panel keys are stable IDs such as `mixer` or `custom.8`, independent of the display language. Set `canvas.grid` to `full`, `beats`, `bars` or `off`. `canvas.min_spacing` accepts 4 to 40 logical points. Omit `grid_color` and `feedback` from `canvas` to follow the panel's secondary and focus colors. Omit `velocity_height`, `step_height` and `strip_gap` to use automatic sizing.

## Customize shortcuts

See [shortcut presets](keymaps.md) to compare DAW layouts, save a personal copy or share selected overrides.

1. Open **Settings → Keyboard & Mouse → Keyboard & Layers** and search by name, command ID, key or condition. Choose **Add binding** or select an existing row and click **Duplicate binding**. See [Keyboard and layers](keyboard.md) for live playing and layer switches.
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
