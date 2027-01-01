# Mixer canvas and module networks

English | [中文](mixer-network.zh.md)

[User guide](guide.md) · [Studio tour](studio.md)

Use **Mixer** to arrange channels and connect tracks. Open **Chains** to build a series or parallel signal path on one track. Moving a channel changes your desktop layout. Changing a connection edits the project.

## Arrange the canvas

- Drag the title of a track, bus or **Master**. To move several nodes, drag a box from empty space, then drag any selected title. Release inside the canvas to keep the positions. Moving outside the canvas or losing focus cancels the drag.
- Scroll or drag the background with the middle mouse button to pan. **Pan view** lets you pan with the primary button. Turn it off to box-select again. Use **−** and **+** to zoom, **Focus selection** to return to the controls or **Fit all** to find a missing node.
- Use the triangle on a title to collapse or expand a node. If controls are hidden, zoom in and expand it to see the meter, gain, pan, mute, solo and devices. Click a track title to select it for automation.
- **Auto arrange** groups tracks by their main destination. Each group wraps independently using the sizes of its expanded and folded nodes. Mixer aims for a compact, roughly square layout with inputs to the left of their buses. Sends and sidechains help bring related channels closer. You can still move any node by hand.
- **Single row** puts the tracks in Arrangement order followed by Master. In a narrow panel, look for both layout commands under **Mixer layout** or **…**. Both follow the interface animation setting.

Changing the panel's proportions leaves the result of **Auto arrange** unchanged. On large projects, **Auto arrange** can leave some channels outside the view to keep the controls usable. Pan to reach them or choose **Fit all** to see the whole signal path without moving any nodes.

The desktop saves each node's position and folded state under `desktop.mixer_layouts[project.id]`, keyed by `track.id` or `@master`. Pan, zoom and box selection belong to the current view. To change project order, drag a track header in Arrangement. Canvas layout changes leave the project revision and undo history alone.

## Connect tracks

Mixer shows all three kinds of cable together. Cables run behind cards and through gaps where space allows. Hover over a node to trace its inputs and outputs, or over a visible segment to check the endpoints. Tracing, selecting or reconnecting a cable brings it to the front along the same path. Click an exposed segment away from a crossing to pick one cable. Clicking over a card still operates its controls.

| To do this | Drag from | Drop on | Result |
| --- | --- | --- | --- |
| Change the main output | Round output | Round track input or Master | A solid blue line replaces the previous main path. |
| Add a parallel send | Square **+** | Round track input | A dashed green line feeds the destination mix and keeps the main path. |
| Add a sidechain | Square **+** | Diamond insert input | A dotted orange line feeds a separate input and keeps the main path. |

For example, choose **Add bus** in the [Sketch project](../assets/templates/Sketch.veltopack). Drag the round output of **Low Kick** to the new bus. Drag **+** on **Soft Hats** to the same input. Of these two tracks, only **Soft Hats** still reaches Master directly. To return **Low Kick** to its original destination, drag its round output to Master.

- Valid inputs light up and snap to the cable. Release over empty space to cancel. Choose an input after release if one diamond represents several ports. A sidechain address is `track:slot` for bus 1 or `track:slot:bus` for a specific bus. An offline port reserves a route without proving that a processor supports it. Check the available inputs in **Sends and inserts**.
- Drag an existing cable to reconnect it. Clicking a cable opens the nearest line. Check the source and send ID before editing. New sends start at 0 dB post-fader. Click a send to change the level (−90 to +12 dB), switch between pre- and post-fader, or delete it. Each accepted change is one undo step. The public operations are `edit_track` for main outputs, `edit_routing` for sends and `set_parameter` for levels.
- Feedback paths are unavailable, including paths through muted sends or sidechains. Auxiliary output routes and network-owned wiring are read-only on this canvas. Use the controls that own those connections.

## Build a chain

Choose a track. In **Mixer**, open **Chains**. In a narrow panel, look for **FX**. In **Module network**, check **Track** and **Output**. A dot marks tracks with a saved chain. The output defaults to the existing destination for a new chain.

1. Choose **Add in series** and pick an available effect. Select a cable first to insert there, or leave it unselected to append. An instrument always goes first.
2. Select a connected effect and choose **Add in parallel**. Pick a second effect. The editor inserts a split before the pair and a merge after it. For manual wiring, choose **Add unconnected**, then drag an output to an input or click the two ports in order. To remove a connection, select it at its midpoint or under **Cables**, then choose **Delete cable**.
3. Choose **Group modules**, select the members and choose **Create group**. Use **Collapse group** to hide the internal wiring. Select the folded card or find it under **Module groups** to expand or ungroup it. Group membership is saved with the network. Card positions and folding last only in this editor window.
4. Choose **Preview changes** to review the local plan, including tracks, sends, slots and removals. **Back to draft** resumes editing. Only **Apply** submits the replacement to the engine. If the revision changes, use **Review against current revision** when available, or **Discard draft** to reopen the saved version.

## Replace a network through the API

Read `document.revision`, `document.project` and `document.source` from `get`. Resolve any `document.error` first. Each saved network occupies one source line beginning with `# velto-network` followed by a space and compact JSON. The declaration and the physical tracks, routes and devices must agree. Changing only the declaration can invalidate the project.

In a [managed session](collaboration.md), the network requires project-wide access with `structure` and `plugins`. Committing requires `edit`. A transaction preview requires `edit` or `propose`. [Scripts](automation.md) need `project.write` and `plugins.write` for the edit or preview. Access to the plug-in catalog is separate. In a managed session only the verified desktop can list it.

Send `edit_network` with the current `revision` and a complete `network` object. For `preview_transaction` or `transaction`, put the revision on the outer request and make `edit_network` the only item in `edits`. The result contains `revision`, `preview`, `changed`, `count` (1) and `status`. A preview also returns the proposed `project` and `source`. Read instance IDs from the devices. A changed commit creates one undo step. Preview, rejection and unchanged edits create none. On conflict, read the latest document and reconcile the whole network before retrying.

### Fields and connections

| Object | Fields and rules |
| --- | --- |
| `Network` | `id`, `source`, `target`, `nodes`, `edges`, `groups`. Use an existing source track. Each source can own one network. Keep its ID and source when replacing it. Set `target` to another existing track ID or `null` for Master. |
| `Node` | `id`, `name`, `kind` and optional `device`. Reserve `input` and `output` for the boundary ports. A new node needs a free track ID. Use a new ID to change its kind. |
| `Edge` | `id`, `from`, `to`. Connect a node output to a node's main input. Exactly one edge leaves `input` (the source) and exactly one enters `output` (the destination). |
| `Group` | `id`, `name`, `nodes`. List one or more distinct node IDs from this network. A node can belong to at most one group. A group adds no audio path. |
| `device` | `format`, `class_id`, `fingerprint`, `instance_id`, `bypassed` (boolean). New devices must match a successful [plug-in scan](plugin-discovery.md) by format, class, fingerprint and role. Use a fresh instance ID for each placement or replacement. |

The network rejects unknown fields. Follow the [project's identifier rules](guide.md), including the 128-byte limit. Every network, node, edge, group and instance needs a unique ID. Never reuse an ID across networks or kinds. Node and group names must be nonblank single lines of at most 256 UTF-8 bytes. Use nonzero uppercase hexadecimal class IDs for `vst2` (8 digits) and `vst3` (32 digits). Keep `clap` IDs case-sensitive. Use the exact 64 lowercase hexadecimal digits of the module's SHA-256 fingerprint.

| `kind` | Inputs | Outputs | Physical placement |
| --- | --- | --- | --- |
| `instrument` | 1 from `input` | 1 | A pinned device in the first slot of the source, so it receives the source notes. The slot ID is the node ID. |
| `effect` | 1 | 1 | A dedicated track with a pinned device. The track and slot both use the node ID. |
| `split` | 1 | 2 to 17 | A track without a device. The lexicographically smallest outgoing edge ID selects the main output. Each remaining edge becomes a post-fader send with that ID, initially at 0 dB. |
| `merge` | 2 or more | 1 | A track without a device that sums the branches. |

Every node must lie on a path from `input` to `output`. Direct `input` to `output` and `split` to `merge` connections are empty branches. They are invalid, as are repeated endpoint pairs, self-connections, dangling ports and cycles. Use regular sends for sidechains. External routes cannot tap into internal nodes.

For an instrument, choose a source without media clips, incoming main audio, an occupied first device or an instrument part. Keep sidechains and auxiliary sends off the network instrument. Thaw frozen tracks before editing. The engine can reject a change while the host is busy or an affected processor is active. Stop the affected processor before retrying. Editing never starts or reloads a [plug-in host](plugin-host.md).

### Preview a parallel network

This JavaScript function builds a request without sending it. Use the current revision of a Sketch copy with no chain on `keys` and with the example IDs free. Pass a successfully scanned module from `modules` in the `list_plugins` response and an entry from its `classes` with `role` equal to `effect`. Both branches use the same plug-in class with separate instances. The dry instance is bypassed.

```js
function parallelPreview(revision, module, effect) {
  const device = (instance_id, bypassed) => ({
    format: module.format, instance_id, bypassed,
    class_id: module.format === "clap" ? effect.cid : effect.cid.toUpperCase(),
    fingerprint: module.fingerprint.toLowerCase()
  })
  const network = {
    id: "keys_mix", source: "keys", target: null,
    nodes: [
      {id: "fork", name: "Split", kind: "split"},
      {id: "wet", name: "Wet", kind: "effect", device: device("wet_fx", false)},
      {id: "dry", name: "Dry", kind: "effect", device: device("dry_fx", true)},
      {id: "sum", name: "Sum", kind: "merge"}
    ],
    edges: [
      {id: "entry", from: "input", to: "fork"},
      {id: "b_dry", from: "fork", to: "dry"},
      {id: "a_wet", from: "fork", to: "wet"},
      {id: "wet_out", from: "wet", to: "sum"},
      {id: "dry_out", from: "dry", to: "sum"},
      {id: "exit", from: "sum", to: "output"}
    ],
    groups: [{id: "pair", name: "Blend", nodes: ["wet", "dry"]}]
  }
  return {op: "preview_transaction", revision, edits: [{op: "edit_network", network}]}
}
```

Check the proposed tracks in the preview. The main signal passes from `keys` through `fork`, `wet` and `sum` to `Master`. The engine chooses this path because `a_wet` sorts before `b_dry`, regardless of array order. The `b_dry` send routes the signal through `dry` to `sum`. Both paths contribute to the sum, so check the levels before playback. To commit, send the same request with `op` set to `transaction` and the same revision.

### Chain, copy or remove networks

- **Cascade.** Create a bus first and read its ID. Set the first network's `target` to that ID. In a separate edit, use the bus as the next network's `source` with `target: null`. The second chain processes everything arriving at the bus. Removing either chain leaves the other in place. A generated track cannot serve as another network's source or target.
- **Copy.** Choose a track with no network, start with an empty draft, set **Output** and choose **Reuse chain**. Select a saved chain in this project. The copy preserves routing, groups, device pins and bypass flags. It assigns new IDs to the network, nodes, edges, groups and instances. It does not copy parameter snapshots, channel settings or send levels. Check dependencies before applying.
- **Rust clients.** In `velto_protocol::network`, `read(&document.source)` reads the declarations and checks cross-network IDs and dependencies. `Network::validate` checks one graph. `Network::plan` returns the source row followed by generated tracks in dependency order. `template.instantiate("pad_mix", "pad", None)` makes an independent copy for `pad` routed to Master. Submit the returned network with `edit_network`. These helpers cannot check project occupancy or local plug-in availability.
- **Remove.** With no pending changes, choose **Remove chain**, review and apply. For the example above, replace `42` with the latest revision and send the following request. Keep the saved ID, source and current target. All three empty arrays together request removal. The engine reconnects the source directly to that target and removes the declaration. An empty network cannot be saved as a declaration.

```json
{"op":"edit_network","revision":42,"network":{"id":"keys_mix","source":"keys","target":null,"nodes":[],"edges":[],"groups":[]}}
```

The engine preserves unrelated source inserts and sends. Before removing a generated track, move its clips and automation. Resolve references such as curves, key maps and instrument parts. Restore any names and mixer settings you changed independently. Reset affected send gains to 0 dB and reserved slot delays to zero before disconnecting them. A saved `plugin_state` can remain as an unplaced checkpoint. Its instance ID remains occupied.

## Check routing and latency

The engine uses the same `Project::routing` graph for ordinary tracks and networks. Shorter paths wait for the latest input at a merge, bus, sidechain join or Master. For example, if the main input reaches an insert at frame 3 and its sidechain reaches it at frame 13, the main input waits 10 frames. With a 7-frame insert delay, the auxiliary outputs leave at frame 20. Later inserts on the same strip affect only the signal that continues through them.

Request `{"op":"get_context","fields":["graph"]}` to inspect order, edges and delays in frames. Scripts need `graph.read`. New slots reserve zero frames. The graph reports project reservations. For a running group, read `hosts[].latency_frames` in the `list_plugin_hosts` response. The live plan uses this group total in place of the delays reserved for the occupied slots. The total includes the sum of native delays and one [pipeline delay](plugin-host.md) at the current sample rate. A valid offline plan cannot guarantee that the live chain fits.

- Each network allows up to 64 nodes, 128 edges and 64 groups. The declaration including its prefix must fit in 16 KiB. The project source limit is 4 MiB.
- Generated tracks count toward the 1,024-track project limit. Allow up to 16 inserts and 16 sends per track, 2,048 inserts and sends combined across the project.
- Each insert can reserve 0 to 16,384 frames. The path limit is 65,536 frames. The graph can reserve up to 2,097,152 stereo frames for delays. Check the whole route across cascaded networks.
