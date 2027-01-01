# Separate a clip with UVR6

English | [中文](separation.zh.md)

Install the UVR6 GUI and the models you need on this computer. Open a project package in the desktop that the engine launched. Velto does not install software or download models. In a [managed session](collaboration.md), the desktop needs project-wide `files`, `edit` and `structure` access. Listening also requires `devices`. Scripts, nested actions and other clients cannot approve a handoff.

## Send one copy

1. In Arrangement, right-click an unmuted media clip in the current track version and choose **Separate stems with UVR6…**. A clip with an ARA binding is ineligible even when bypassed.
2. Enter the absolute path to the installed GUI executable and choose **Remember location**. On macOS, use the executable inside the application bundle. The location is a private local setting outside the project and its history.
3. Choose **Whole clip** or **Selected range**. The selected range is the overlap with the clip, shown in project beats. If necessary, choose **Prepare** to load the source under the current media permissions.
4. Check **Allow this copy once**, then **Open UVR6**. Velto uses the current source snapshot to make a private WAV of the selected interval. The copy includes clip edits and excludes track effects. Velto starts the GUI with an offline request, a private profile and the copy. The original file and project path stay in Velto. A remembered location never approves another copy.

## Check and listen

Choose a two-stem or four-stem separation in UVR6. Keep WAV output and the indicated results folder. Follow progress and use **Stop** in UVR6. **Cancel handoff** discards Velto's job and requests cleanup. It leaves the external application running. Files still in use may remain until that window exits.

When processing finishes, choose **Finished in UVR6 · Check results** in Velto. Return exactly one complete set of vocals and instrumental, or vocals, drums, bass and other. Keep the stem labels in parentheses, as in `input_(Vocals).wav` and `input_(Instrumental).wav`. A numeric batch prefix such as `1_` must match across the set. Extra files, subfolders, mixed batches and duration differences of more than one output frame prevent acceptance. Finish writing the files or correct the result set and check again. The input and each stem are limited to 16,777,216 frames. Decoded results together can use up to 512 MiB.

Stop playback, disarm recording and enable an [audio output](devices.md) before listening. Compare **Original clip**, **Listen solo** and **Listen to checked stems** at the same position. Listening leaves the import checkboxes unchanged. Velto never opens a device for a preview.

## Import or return later

No stems are checked initially. Check at least one to enable **Import checked stems**. Only checked stems become package members. Each starts on a new track at the beginning of the chosen range. Two or more new tracks form an edit group by default, with no linked controls. The original stays audible by default.

**Mute only the original range** splits the original at interior boundaries and mutes only that placement or section. Other uses of the source stay audible. If a cut would disturb a fade or detach clip automation, leave the original audible. One undo reverses the import, grouping and optional mute. The package can retain media for redo and resource history. A managed draft still needs the usual [package save](project-packages.md).

Use **Return later** or **Import later** and reopen from the clip menu in the same session. A retryable package conflict keeps your choices. Changing the project revision, reloading media, changing the desktop grant, relinking or disconnecting ends the handoff. Start again with fresh approval.

## Operation reference

The [separation request](../protocol/src/separation.rs) uses `op=separation`. The [engine](../engine/src/session/media/separation.rs) checks the desktop on each request. A `separation_ended` reply invalidates the job. Only a current job can resume.

| Action | Inputs and effect |
| --- | --- |
| `inspect` | Send `revision`, `clip_uid` and optional `prepare`. Read the configured executable, preparation generation and fingerprint. |
| `configure` | Store `executable` without launching it. Finish an active handoff first. |
| `start` | Supply the inspected `revision`, `clip_uid`, `media_generation`, `fingerprint`, `executable` and explicit `authorized` approval. Optional `selection` uses half-open project beats. Keep the returned `job`. |
| `status`, `collect` | Poll with `job` to advance preparation or checking. Request collection explicitly when UVR6 finishes. Status describes Velto's phase and the preview position. |
| `audition` | Supply `job`, optional `seconds` and `listen` with `source=original` or `source=stems` and a list of distinct `stems`. Omit `listen` to pause. |
| `import` | Send `job`, `revision` and distinct available `stems`. Defaults are `group=true` and `mute_original=false`. |
| `cancel` | Retire this `job` without editing the project. |

The `media_clip` option `muted true` silences a placement while retaining its media and ARA references. Use `edit_clip` with `action=update` and `muted=false` to restore it.
