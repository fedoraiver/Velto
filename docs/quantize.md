# Curve quantization previews

English | [中文](quantize.zh.md)

The [protocol module](../protocol/src/quantize.rs) takes a resolved `Project` snapshot and points from one target. Each point has a unique `id`, a zero-based project beat `x` and the target's native value `y`. For example, use dB for gain. Convert instance offsets to project beats before calling the module.

Deserialize one of the inputs below and call `input.preview(&project)`. The result is a `Preview` or an English validation error. Use `schemars::schema_for!` with `Quantize`, `Resample`, `Staircase` and `Preview` for their JSON schemas. These are pure Rust calculations. They perform no file access, grant no permissions and leave the revision and undo history unchanged. A client that reads or applies edits must use the existing permission and revision checks. See the [guide](guide.md) for project operations.

## Preview either axis or both

For a [curve lane](studio.md), call `Quantize::preview_in` with the instance's project beat range. Input points must lie between its endpoints, inclusive. The point at the instance start stays there. Moved times stop at the instance edges before conflict resolution and Y snapping.

Start each `Quantize` preview from the same input points. Omit both axes for the original coordinates, supply only `x` for timing, only `y` for values, or both for a combined preview. Each axis accepts `strength` from 0 to 1, default 1. At 0.5 the point travels halfway to the target in that axis's units.

```json
{
  "points": [
    {"id":"a","x":0.91,"y":-7.2},
    {"id":"b","x":1.04,"y":-4.4}
  ],
  "x":{"grid":{"kind":"regular","interval":{"kind":"note","denominator":8}}},
  "y":{"grid":{"kind":"step","min":-90,"max":12,"step":1}},
  "merge":"average"
}
```

In 4/4 both points land on beat 1. Their mean is −5.8 dB. The preview keeps `b` at −6 dB and reports both candidates in `conflicts`.

### X grid

For `grid.kind` set to `regular`, choose an `interval`. Its units also apply to `offset`, `threshold`, direction and strength. All grids start at project zero plus `offset` (default 0).

| Interval | Units and behavior |
| --- | --- |
| `{"kind":"note","denominator":8,"modifier":"triplet"}` | Quarter notes across meter changes. Use powers of two from 1 to 1024. Multiply the straight duration by 2/3 for `triplet` or 3/2 for `dotted`. The default is `straight`. |
| `{"kind":"milliseconds","step":125}` | Elapsed milliseconds through tempo ramps and meter changes. |
| `{"kind":"beats","step":0.25}` | Project beats. One beat follows the active meter denominator. |

For example, after a switch from 4/4 to 6/8 at beat 4, the next quarter note falls at beat 6. A one-beat interval lands at beat 5. Both conversions use the project's [time map](../protocol/src/time_map.rs).

- Optionally add `feel` alongside `interval`. The default is `{"kind":"straight"}`. Set `{"kind":"swing","amount":0.3333333333333333}` to delay odd ticks by one third of a step. A groove such as `{"kind":"groove","offsets":[0,0.2,-0.1]}` repeats its signed fractions of a step. Use 1 to 1,024 offsets, each strictly between −1 and 1. Keep ticks in increasing order across the repeat boundary.
- To snap to supplied note starts, ends or markers, use `"grid":{"kind":"anchors","beats":[1,2.5,4]}`. Add the placement's start to each local note start, then add the note length for its end. Positions, offset and threshold use project beats.
- `direction` selects `nearest` (default, earlier on ties), `earlier` or `later`. A point on a target stays there. Ignore targets outside the project. If no eligible target exists or its distance exceeds the optional nonnegative `threshold`, keep X unchanged.
- `preserve_endpoints:true` pins the earliest and latest X. Interior moves that would reach or cross either boundary leave X unchanged. Y remains independent.

### Y grid

| Grid | Behavior |
| --- | --- |
| `{"kind":"step","min":-90,"max":12,"step":1}` | Native steps from `min` through the last step within range. |
| `{"kind":"levels","min":-1,"max":1,"count":5}` | Equally spaced values, here −1, −0.5, 0, 0.5 and 1. |
| `{"kind":"allowed","values":[-12,-6,0]}` | Nearest listed native value. The list may be unsorted. |
| `{"kind":"pitch_bend","range_semitones":12,"step_semitones":1}` | Use the target's available range on each side of zero. Convert signed MIDI integers using 8,192 negative and 8,191 positive steps. Snap in semitones, apply strength in native units and round once to an integer. |

Steps and levels require increasing limits containing all input values. Ties choose the lower value for steps, levels and lists. With partial strength, the result may lie between snap targets. Bend ties go away from zero. Supply a positive bend range and step. If the range is unknown, omit bend quantization.

## Resample or make a staircase

`Resample` replaces interior points with samples from one fixed interval. It keeps both endpoints even off the grid. The optional `offset` uses the interval units. Use `linear` (default) to interpolate in project beats or `hold` to read the previous value. The output uses the same interpolation.

```json
{
  "points":[{"id":"a","x":0,"y":0},{"id":"b","x":2,"y":1}],
  "interval":{"kind":"beats","step":0.5},
  "interpolation":"linear"
}
```

This produces five points with values 0, 0.25, 0.5, 0.75 and 1. For `Staircase`, pass just `points` and optionally `merge`. It requests `hold` between existing points. To combine the two, pass the resampled points to `Staircase`.

## Conflicts, IDs and limits

1. All previews sort by beat, keeping input order for exact ties. Quantization moves X first. Each group at the same beat under `BeatRange::same_beat` keeps the last point's ID, including when both axes are off. `merge` chooses `last` (default), `average`, `minimum` or `maximum` for Y. Each conflict reports `candidates` and `kept_id`. Quantization then applies Y. Its `interpolation:null` preserves the surviving point's outgoing shape.
2. Resampling reuses the ID of an existing point at a sampled beat. Other samples receive deterministic preview IDs based on the beat's floating-point bits, with numeric suffixes to avoid every input ID. Use `generated_ids` to allocate persistent IDs when applying the result. Compare input and output IDs to find removed points.
3. Use at most 100,000 input and output points, 200,000 anchors and 100,000 allowed values or levels. Levels require at least two values. IDs must be nonblank, free of control characters and at most 128 UTF-8 bytes. Use finite numbers, positive intervals and beats from zero through the project end. Empty input is valid. Invalid or unresolvable grids and oversized results fail the entire preview. No sampling interval is widened automatically.
