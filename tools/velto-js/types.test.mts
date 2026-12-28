// Compile with tsc --strict --noEmit --module nodenext. No engine is required.
import type { Edit, VeltoClient } from "./index.mjs";

async function checkClient(client: VeltoClient) {
  const page = await client.query("notes", { fields: ["track", "id", "clip"], limit: 1 });
  const [note] = page.items;
  // @ts-expect-error Projected rows omit unrequested fields.
  note.velocity;
  // @ts-expect-error Tracks have no note velocity column.
  await client.query("tracks", { fields: ["velocity"] });
  const selection = { track: note.track, clip: note.clip, note_ids: [note.id] };
  const ctx = await client.getContext({ selection, fields: ["selection"] });
  // @ts-expect-error The graph was omitted from this snapshot.
  ctx.graph;
  const edits: Edit[] = ctx.selection.notes.map(n => ({
    op: "edit_note", action: "update", track: n.track, clip: n.clip_uid, note_id: n.id, velocity: 99,
  }));
  const { items: parameters } = await client.query("parameters", { filter: { automatable: true } });
  const { address } = parameters[0];
  const { value } = await client.getParameter(address, 0);
  const { items: curves } = await client.query("curve_instances");
  for (const curve of curves) {
    const position = curve.domain.unit === "velocity" ? { note_id: note.id } : { beat: 0 };
    const result = await client.sampleCurve(curve.target, position);
    if (result.source === curve.source) edits.push({ op: "edit_curves",
      changes: [{ action: "update_instance", id: curve.id, from: curve.transform.from }] });
  }
  if (typeof value === "number") {
    edits.push({ op: "set_parameter", address, value, record_at: 1.5 });
    edits.push({ op: "edit_automation", address, action: "add", beat: 2, value, curve: "hold" });
  }
  const devices = await client.listPluginDevices();
  for (const { instance_id: instance } of devices.devices) {
    await client.editPluginDevice(devices.revision, { action: "bypass", instance, bypassed: true });
    // @ts-expect-error Project edits cannot approve native execution.
    await client.editPluginDevice(devices.revision, { action: "delete", instance, load_authorized: true });
  }
  const { project } = await client.getContext({ fields: ["project"] });
  const { graph } = await client.getContext({ fields: ["graph"] });
  graph?.edges.filter(e => e.kind === "send" && e.tap === "pre");
  edits.push({ op: "edit_routing", track: "keys", kind: "insert",
    action: "add", id: "key", position: 0, latency_frames: 64 });
  edits.push({ op: "edit_routing", track: "kick", kind: "send", action: "add",
    id: "control", target: "keys:key", tap: "post", gain_db: -6 });
  // @ts-expect-error A new send needs a stable target.
  edits.push({ op: "edit_routing", track: "keys", kind: "send", action: "add" });
  if (project && !project.id_persisted) edits.push({ op: "persist_project_id" });
  const time = await client.convertTime({ bar: 2, beat_in_bar: 1.5 });
  await client.convertTime({ frame: time.frame, sample_rate: time.sample_rate });
  // @ts-expect-error Specify exactly one time coordinate.
  await client.convertTime({ beat: 1, seconds: 1 });
  edits.push({ op: "edit_time_map", changes: [{ id: "rise", action: "add",
    bar: time.bar, tempo: 130, curve: "linear" }] });
  const preview = await client.previewTransaction(ctx.revision, edits);
  if (project && project.id !== preview.project.id) throw new Error("Unexpected project ID");
  if (preview.project.tracks.length && preview.changed) {
    const result = await client.transaction(preview.revision, edits);
    await client.undo(result.revision);
    // @ts-expect-error Only previews return the proposed source.
    result.source;
  }
  const start = await client.executeAction("user.probe", { selection, revision: page.revision });
  if (start.job !== undefined) {
    const task = await client.waitForAction(start.job);
    if (task.state === "failed") throw new Error(task.error);
  }
  const changes = await client.getChanges();
  if (!changes.rate_limited && changes.truncated) await client.get();
}
