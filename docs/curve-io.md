# Import, transform and export curves

English | [中文](curve-io.zh.md)

## Preview and commit

Call `preview_curve_import` on a valid project. This example fits two repetitions between beats 2 and 6 and maps one shape to two parameters on track `keys`. Choose unoccupied targets. Omit `targets` to preview every path or to add only reusable sources.

```json
{"op":"preview_curve_import",
 "input":{"format":"svg","text":"M0 1 Q0.5 0 1 1"},
 "options":{"start":2,"length":4,"repeat":2,"fold":"split"},
 "targets":[{"path":0,"target":"midi:keys:1:cc:1","from":20,"to":110},
            {"path":0,"target":"mock:keys:wet","from":80,"to":10}]}
```

Each entry in `result.paths` gives an `index`, a project `start` and a normalized `source`. Draw each source point at `start + beat`, respecting its outgoing curve and any `incoming` value. Use the same path index for every target that should share a shape. The optional `from` and `to` default to the native domain limits and can descend.

Review the preview and send its `revision` and `changes` to [`edit_curves`](guide.md). The engine checks the complete mapping, including target ranges and overlaps. One undo restores all sources and instances. A stale revision fails. Preview again after an edit. Discarding a preview changes no project, file or history.

## Inputs and brushes

Supply one `input` object. For a file outside the package, supply its absolute path, for example `{"format":"csv","path":"C:/Curves/stroke.csv"}` on Windows. For clipboard text use `text` instead of `path`. Clients handle the clipboard. For generated points pass `{"format":"points","points":[[0,0],[1,1]]}`.

| Format | Input |
| --- | --- |
| `csv` or `txt` | One value or a time and value per line. Use commas for CSV and whitespace for TXT. Optional headers are `value`, `x,y`, `time,value` or `beat,value` with the corresponding separator. Blank lines and lines beginning with `#` are ignored. |
| `json` | An array of numbers, pairs or `{"x":0,"y":1}` objects. Keep a consistent column count. |
| `svg` | Raw path data or plain SVG paths and groups. Curved segments are sampled. The top of the view box maps to one. Without a view box the drawing's vertical extent sets the range. Each output spans one beat before stretching. |
| `png` | A static local PNG file, for import only. Trace pixel boundaries, with the top edge of the image at one and the bottom at zero. Each output spans one beat before stretching. |
| `preset` | A version 1 `.velto-curve` brush with a validated native source, including point IDs, handles, holds and boundary values. It contains no target bindings or permissions. |

For SVG choose `options.fold`. The default `split` separates runs at vertical edges and reversals, ordering each by increasing X. `upper` and `lower` trace the corresponding edge of each subpath including crossings. `progress` unfolds by distance along the path and also handles purely vertical strokes. Unsupported elements, scripts, links, styles, transforms and document types fail. No external resources are loaded.

## Trace a PNG

This example follows the upper edge of the largest dark shape on an opaque background. Omit `color` to select by opacity alone.

```json
{"op":"preview_curve_import","input":{"format":"png","path":"C:/Curves/outline.png"},
 "options":{"png":{"min_alpha":128,"color":[0,0,0],"tolerance":32,"largest_only":true},
            "fold":"upper","length":4},
 "targets":[{"path":0,"target":"track:keys:pan","from":1,"to":-1}]}
```

Pixels qualify at or above `min_alpha`, which ranges from 1 to 255 and defaults to 128. If you specify an RGB `color`, each 8-bit channel must also fall within `tolerance`. The tolerance ranges from 0 to 255 and defaults to 32. Diagonal contacts connect. By default outlines include holes and follow scan order, top to bottom then left to right. `largest_only` selects the greatest enclosed area before folding, keeping the first on ties.

Choose `progress` for a full closed perimeter. For `split`, `upper` and `lower`, the engine first replaces vertical pixel steps within a continuous leftward or rightward run with their midpoints. It then applies the SVG folding rules to each contour. Check the resulting indices in `paths` before assigning targets.

Use a regular `.png` file up to 4 MiB, 4096 pixels per side and 4,194,304 pixels total. The engine limits decoded pixels to 16 MiB and traces up to 20,000 exposed pixel edges across the mask. An empty mask, animation, decoding error or exceeded limit rejects the whole preview. Script reads require both `project.read` and `files.read`.

## Placement and shape

- **Time.** Numeric samples use `unit` of `beats`, `seconds` or `milliseconds`. For one column, `sample_step` defaults to one unit. Crop to `crop: [start,end]` in source coordinates, including interpolated boundaries. Align the first retained sample to project beat `start` (default zero). For a selection set `length` to its duration in beats. Omit it to retain speed through the project time map. Set `repeat` from 1 to 128. The selected length covers all repetitions together.
- **Shape.** Set `input_range` to the values representing zero and one. Values outside it are clipped. By default normalized values pass through and other data fits its extrema. Use `flip_x`, `flip_y` and a normalized output `range` such as `[0.1,0.9]`. A native brush keeps its exact shape for placement, stretching and vertical remapping. Other shape processing samples it first and reports `sampled_preset: true`.
- **Processing.** With `blend: {"source":"rise","amount":0.75}` the imported values contribute 75% at the same relative position in each shape. Set `smooth` from 0 to 1 to move interior values toward the mean of their neighbors. Use independent [quantization grids](quantize.md) in `x` (project beats) and `y` (normalized values). Choose `merge` of `last`, `average`, `minimum` or `maximum`. Finally `simplify` sets a vertical error tolerance from 0 to 1. Zero disables simplification.

## Transform native points

Use `preview_curve_transform` with `kind` set to `quantize`, `resample` or `staircase` inside `transform`. Supply the remaining [protocol fields](quantize.md) directly alongside it. In 4/4 these points merge at beat 1 and snap to −6 dB.

```json
{"op":"preview_curve_transform","transform":{"kind":"quantize",
 "points":[{"id":"a","x":0.91,"y":-7.2},{"id":"b","x":1.04,"y":-4.4}],
 "x":{"grid":{"kind":"regular","interval":{"kind":"note","denominator":8}}},
 "y":{"grid":{"kind":"step","min":-90,"max":12,"step":1}},"merge":"average"}}
```

The result includes `revision`, `points`, `generated_ids` and `interpolation`. Both this result and each imported path report `input_count`, same-beat `conflicts`, the largest beat movement `max_shift` and the largest absolute value error at input beats `max_error`. Error uses native units for transforms and normalized units for imports, measured before smoothing against the final shape. It samples the input positions only. These operations never save a project.

## Export and script permissions

Call `export_curve` with `source` set to a source ID or an inline preview shape and `format` set to `svg`, `csv`, `txt`, `json` or `preset`. Omit `path` for `result.text`. Save a brush with `{"op":"export_curve","source":"rise","format":"preset","path":"rise.velto-curve"}`. For other formats the default samples nonlinear segments and includes the source end. Set a positive `interval` in source beats for uniform samples.

Relative export paths start in the directory containing the `.veltopack` file. Choose a new local file with a matching extension. The engine rejects parent traversal, file streams and existing destinations. Use UTF-8 up to 4 MiB. Imports allow 64 paths, 20,000 samples including repetitions, and 128 proposed changes, subject to project limits. Excessive SVG and simplification work fails.

```python
def run(ctx):
    preview = ctx.preview_curve_import(
        {"format": "points", "points": [[0, 0], [0.5, 1], [1, 0]]},
        options={"start": 2, "length": 4},
        targets=[{"target": "midi:keys:1:cc:1"}],
    )
    brush = ctx.export_curve(preview.paths[0].source).text
    with ctx.transaction() as tx:
        tx.edit_curves(preview.changes)
    return brush
```

With `project.read`, scripts can preview imports, call `ctx.preview_curve_transform(kind, points, **options)` and export text. File imports also require `files.read`. These reads share the job's 64-read limit. Curve requests and the final worker reply each allow up to 1 MiB. Committing requires `project.write`. To write a file, grant `project.read`, `files.write` and `actions.invoke` and call `ctx.export_curve("rise", path="rise.velto-curve")` alone, outside previews and edits. It runs on successful job completion and adds no undo step. Only approve [trusted scripts](automation.md).
