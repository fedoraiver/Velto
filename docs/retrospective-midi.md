# Recover a MIDI performance

English | [中文](retrospective-midi.zh.md)

## Recover the last phrase

A direct Velto session keeps recent performances from an approved [MIDI input](midi-ports.md) in memory while the project is open. Retrospective MIDI starts enabled with a ten-minute window and a five-second pause. You can recover a phrase even if you never started a [MIDI take](midi-recording.md).

1. Connect a performance input and play. An input with no routing targets also works. The most recent note onset selects one stream. Console packets, MIDI Learn history, computer-keyboard events and injected messages cannot supply a phrase.
2. Select the destination track. For a performance played while stopped, move the playhead to the desired start. Notes played during transport keep their original beats. Leave enough room in the project.
3. When the status bar shows **MIDI ready**, click **Recover MIDI**. You can do this while holding a key. The snapshot ends at recovery. Velto creates a separate clip without quantizing its notes. It uses the original input before the track's MIDI processors and writes supported controls as editable curves.
4. To extend the clip, select the recovered placement and click **Prepend previous performance**. Repeat to reach earlier phrases on that stream. The placement keeps its UID, earlier notes retain the original pause and existing notes stay at their absolute beats. If the preceding phrase would start before beat zero, move the clip right and try again.

Each successful recovery or prepend creates one undo step. History shows **Recover MIDI** or **Prepend previous performance** and identifies the track and clip you edited. Selecting a different track leaves that entry unchanged. Undo and redo also move the recovery position while the original input remains available. Clearing the buffer leaves the project edits undoable and cannot bring back discarded input. A failed write leaves the previous recovery position intact. A new performance, eviction, deleting the placement or changing its identity can make prepend unavailable. There is no history picker.

## Adjust or clear the buffer

Open the status-bar menu. You can also open **MIDI ports and Learn** in **Settings** and choose **Retrospective MIDI**. Set **Buffer (minutes)** from 1 to 60 and **Pause (seconds)** from 1 to 12. Click **Apply**. Local preferences stay outside project history. Each input holds at most 16,384 events. The time window or event limit can evict older input first.

The pause starts when all keys and sustain pedals on all channels of that stream are up. A pause equal to the threshold starts a new phrase. Changes to the threshold apply to retained input when you recover. With eight seconds between A and B and two seconds between B and C, five seconds recovers B and C. Prepend adds A with its eight-second gap. Two seconds recovers only C. Nine seconds recovers all three. Holding sustain for six seconds of the eight-second gap leaves only two seconds of silence.

**Clear MIDI buffer…** asks for confirmation and clears your buffered performances. **Disable and clear** discards all buffered performances. Re-enabling starts fresh. You also lose access to the buffered input if the stream ends, its route changes or you lose permission. The same applies if you change connection identity, switch projects or close the session. Unrecovered input never enters the project, undo history or a file. Clips already written remain project edits.

## Direct commands and desktop actions

The verified direct desktop can change the settings. Other direct clients must open an approved input on the same persistent connection. Recovery belongs to the connection and source that opened that stream. Reconnecting an identically named port cannot restore previous input. Managed sessions, scripts, aliases, transaction edits and `execute_action` cannot borrow this authority.

Under **Keyboard & Mouse**, you can bind the desktop actions `velto.recover_midi` and `velto.prepend_midi`. They use the current track and selected clip to send the same direct requests as the status bar. Binding an action neither grants access to an input nor exposes a callable action to automation. No shortcut is assigned automatically.

An authorized direct `get` or `sync` returns `retrospective_midi` alongside `status`. Only `settings`, `can_recover`, `can_prepend` and `can_clear` are included. Send each example separately. Replace the sample IDs and revision with current values. For prepend, use the `clip_uid` from a successful recovery and the latest revision. A stale source or revision fails without consuming the phrase. Each edit also uses the normal transaction size limits.

```json
{"op":"retrospective_midi","action":"status"}
```

```json
{"op":"retrospective_midi","action":"recover","project_id":"p_example","revision":42,"track":"keys"}
```

```json
{"op":"retrospective_midi","action":"prepend","project_id":"p_example","revision":43,"track":"keys","clip_uid":"keys:clip1"}
```

```json
{"op":"retrospective_midi","action":"clear"}
```

```json
{"op":"set_retrospective_midi","settings":{"enabled":true,"buffer_minutes":10,"pause_seconds":5}}
```
