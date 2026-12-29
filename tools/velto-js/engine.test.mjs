import assert from "node:assert/strict";
import { execFile, execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { copyFile, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve, toNamespacedPath } from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { previewNote } from "../../examples/javascript/preview.mjs";
import { previewSplit, previewTrim, previewWarp } from "../../examples/javascript/media.mjs";
import { connect, VeltoError } from "./index.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
const target = process.env.CARGO_TARGET_DIR || JSON.parse(execFileSync("cargo", [
  "metadata", "--no-deps", "--offline", "--locked", "--format-version=1",
], { cwd: root, encoding: "utf8", windowsHide: true })).target_directory;
const engine = resolve(root, target, process.env.CARGO_BUILD_TARGET ?? "", "debug",
  process.platform === "win32" ? "velto-engine.exe" : "velto-engine");

async function unusedPort() {
  const server = createServer();
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address();
  await new Promise(resolve => server.close(resolve));
  return port;
}

// Only the test engine loads this local fixture. The client never sends source code.
async function installFixture(dir) {
  const source = `def run(ctx, wait=False):
    import time
    if wait:
        time.sleep(10)
    ctx.log("Read selection")
    return ctx.selection.notes[0].id
`;
  await writeFile(join(dir, "probe.py"), source);
  const manifest = join(dir, "trusted.json");
  await writeFile(manifest, JSON.stringify({ actions: [{
    id: "user.probe", name: "Probe", description: "Read a selected ID",
    path: "probe.py", sha256: createHash("sha256").update(source).digest("hex"),
    permissions: ["selection.read"], when: "notesSelected",
    inputSchema: { type: "object", properties: { wait: { type: "boolean" } } },
  }] }));
  return manifest;
}

async function startEngine(t, { withWorker = false, example = "Sketch.velto" } = {}) {
  const dir = await mkdtemp(join(await realpath(tmpdir()), "velto-js-"));
  const project = join(dir, "copy.velto");
  const settings = join(dir, "settings.json");
  let client, child, closed;
  async function stop() {
    client?.close();
    child?.kill();
    await closed;
  }
  t.after(async () => {
    await stop();
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  });
  await copyFile(join(root, "examples", example), project);
  async function open() {
    const port = await unusedPort();
    const args = [project, "--settings", settings, "--port", String(port)];
    if (withWorker) args.push("--actions", await installFixture(dir));
    child = spawn(engine, args, { cwd: dir, windowsHide: true, stdio: ["ignore", "ignore", "pipe"] });
    closed = new Promise(resolve => child.once("close", resolve));
    await once(child, "spawn");
    const lines = createInterface({ input: child.stderr });
    const [banner] = await once(lines, "line", { signal: AbortSignal.timeout(10000) });
    assert.ok(banner.includes(`ws://127.0.0.1:${port}/v1`), banner);
    client = await connect({ port });
    const snapshot = await client.get();
    assert.equal(toNamespacedPath(snapshot.document.file), toNamespacedPath(project));
    assert.equal(toNamespacedPath(snapshot.settings_file), toNamespacedPath(settings));
    assert.equal(snapshot.document.error, null);
    return { client, port, dir, project, snapshot, reopen };
  }
  async function reopen() {
    await stop();
    return open();
  }
  return open();
}

const mediaExample = { example: "javascript/Media.velto" };
const placeholder = Buffer.from([0, 7, 255, 13, 10]);

test("keyboard presets keep custom edits, removals and layer choices across clients", async t => {
  const { client, port, project, snapshot, reopen } = await startEngine(t, mediaExample);
  const before = await readFile(project);
  const peer = await connect({ port });
  t.after(() => peer.close());
  const initial = await client.getKeymaps();
  assert.equal(initial.active, "velto");
  assert.equal(initial.active_mouse, "velto");
  const bundled = initial.presets.filter(p => p.builtin);
  assert.equal(bundled.length, 9);
  for (const { id } of bundled) {
    const map = await peer.getKeymaps({ id });
    assert.deepEqual(map.unavailable, [], id);
    assert.deepEqual(map.mouse_unavailable, [], id);
    assert.ok(map.mouse_preview.keys.length > 0, id);
    assert.equal(map.settings_version, initial.settings_version);
  }
  const mixer = "velto.toggle_mixer";
  const fl = await peer.getKeymaps({ id: "fl_studio", key: "F9" });
  assert.deepEqual(fl.preview.keys.map(b => b.command), [mixer]);
  const both = await client.getKeymaps({ id: "fl_studio", key: "F9", keep_switches: true });
  assert.ok(both.preview.conflicts.some(c => c.binding === "switch-drums"));
  const copied = await client.setKeymap(fl.settings_version, {
    action: "clone", id: "fl_studio", new_id: "mine", name: "My Studio", inherit: true,
  });
  await assert.rejects(peer.setKeymap(initial.settings_version, { action: "replace", keys: [] }),
    { code: "conflict" });
  await peer.setKeymap(copied.settings_version, { action: "switch", id: "mine" });
  const local = await client.getKeymaps();
  const keys = local.preview.keys.filter(b => b.command !== "velto.toggle_piano")
    .map(b => b.command === mixer ? { ...b, key: "ctrl+f11" } : b);
  const changed = await client.setKeymap(local.settings_version, { action: "replace", keys });
  const delta = (await peer.getKeymaps()).preset;
  assert.equal(delta.base.id, "fl_studio");
  assert.equal(delta.keys.length, 1);
  assert.equal(delta.removed.length, 1);
  const away = await peer.setKeymap(changed.settings_version, { action: "switch", id: "cubase" });
  await client.setKeymap(away.settings_version, { action: "switch", id: "mine" });
  assert.equal((await client.get()).revision, snapshot.revision);
  peer.close();
  const next = await reopen();
  assert.deepEqual((await next.client.getKeymaps()).preview.keys, keys);
  assert.deepEqual((await next.client.getKeymaps({ key: "F9" })).preview.keys, []);
  assert.deepEqual((await next.client.getKeymaps({ command: mixer })).preview.keys.map(b => b.key),
    ["ctrl+f11"]);
  assert.equal((await next.client.get()).revision, next.snapshot.revision);
  assert.deepEqual(await readFile(project), before);
});

test("mouse presets keep edits independent of keyboard activation and project undo", async t => {
  const { client, reopen, project, snapshot } = await startEngine(t, mediaExample);
  const before = await readFile(project);
  const fl = await client.getKeymaps({ id: "fl_studio" });
  const deletion = fl.mouse_preview.keys.find(b => b.command === "note.delete_at_pointer");
  assert.equal(deletion.key, "right");
  const change = await client.setKeymap(fl.settings_version, {
    action: "switch", scope: "mouse", id: "fl_studio",
  });
  assert.equal(change.active, "velto");
  assert.equal(change.active_mouse, "fl_studio");
  const edited = fl.mouse_preview.keys.map(b => b.id === deletion.id ? { ...b, key: "Alt+right" } : b);
  const saved = await client.setKeymap(change.settings_version, { action: "replace_mouse", mouse: edited });
  const switched = await client.setKeymap(saved.settings_version, {
    action: "switch", scope: "keyboard", id: "cubase",
  });
  assert.equal(switched.active_mouse, "fl_studio");
  assert.equal((await client.get()).revision, snapshot.revision);
  const next = await reopen();
  const preferences = await next.client.getKeymaps();
  assert.equal(preferences.active, "cubase");
  assert.equal(preferences.active_mouse, "fl_studio");
  const read = await next.client.getKeymaps({ id: preferences.active_mouse, binding: deletion.id });
  assert.deepEqual(read.mouse_preview.keys.map(b => b.key), ["Alt+right"]);
  await next.client.setKeymap(read.settings_version, { action: "reset", scope: "mouse", binding: deletion.id });
  const reset = await next.client.getKeymaps({ id: "fl_studio", binding: deletion.id });
  assert.deepEqual(reset.mouse_preview.keys.map(b => b.key), ["right"]);
  assert.deepEqual(await readFile(project), before);
});

test("a MIDI event batch skips the count-in, wraps at the loop and undoes once", async t => {
  const { client, snapshot, project } = await startEngine(t, mediaExample);
  const before = await readFile(project);
  const base = { project_id: snapshot.document.project.id, revision: snapshot.revision,
    targets: [{ track: "lead", clip_uid: "lead:guide" }] };
  const cc = { source: "trace", window: "main", target: "lead", channel: 1, action: "cc", controller: 11 };
  // At 120 BPM, the count-in ends at 500 ms and the first wrap is at 1000 ms.
  const request = { ...base, action: "commit", beat: 0, count_in_beats: 1,
    loop_range: { start: 0, end: 1 }, time_us: 1250000, events: [
      { ...cc, trigger_id: "early", time_us: 200000, value: 9 },
      { ...cc, trigger_id: "first", time_us: 600000, value: 50 },
      { ...cc, trigger_id: "second", time_us: 1100000, value: 80 },
    ] };
  await assert.rejects(client.midiRecording({ ...request, count_in_beats: 33 }), { code: "invalid" });
  assert.deepEqual(await readFile(project), before);
  const saved = await client.midiRecording(request);
  assert.equal(saved.active, false);
  assert.equal(saved.controls, 2);
  assert.equal(saved.revision, base.revision + 1);
  assert.equal((await client.sampleCurve("midi:lead:1:cc:11", { beat: 0.25 })).value, 80);
  await assert.rejects(client.midiRecording(request), { code: "conflict" });
  await client.undo(saved.revision);
  assert.deepEqual(await readFile(project), before);
});

test("unprepared media returns only metadata and rejects a stale generation", async t => {
  const { client, snapshot } = await startEngine(t, mediaExample);
  const { revision, media_generation } = snapshot;
  const request = { clip_uid: "lead:take", start: 0, end: 1, columns: 40, media_generation };
  const page = await client.readMediaPeaks(revision, request);
  assert.equal(page.prepared, false);
  assert.equal(page.id, "voice");
  assert.equal(page.media_generation, media_generation);
  assert.equal(page.next_offset, null);
  assert.deepEqual(page.peaks, []);
  await assert.rejects(client.readMediaPeaks(revision, { ...request, media_generation: media_generation + 1 }),
    { code: "conflict" });
  assert.equal((await client.get()).revision, revision);
});

test("media references, explicit checks and parameter edits share the live revision", async t => {
  const { client, snapshot, dir, project, reopen } = await startEngine(t);
  const before = await readFile(project);
  const path = join(dir, "take.mock");
  await writeFile(path, placeholder);
  const { tools } = await client.describe();
  assert.ok(tools.find(tool => tool.name === "edit_media").inputSchema.properties.duration_seconds);
  const action = await client.describeAction("velto.check_media");
  assert.deepEqual(action.permissions.sort(), ["actions.invoke", "media.read", "project.read"]);
  const added = await client.editMedia(snapshot.revision, { action: "add", id: "take", path: "lost.mock" });
  assert.equal(added.revision, snapshot.revision + 1);
  assert.deepEqual((await client.checkMedia(added.revision)).items, [{ id: "take", state: "missing" }]);
  await assert.rejects(client.checkMedia(snapshot.revision, "take"), { code: "conflict" });
  const address = "track:keys:gain";
  const { value } = await client.getParameter(address);
  const edits = [
    { op: "edit_media", action: "relink", id: "take", path: "take.mock", duration_seconds: 10 },
    { op: "set_parameter", address, value: -9 },
  ];
  const preview = await client.previewTransaction(added.revision, edits);
  assert.equal(preview.project.media[0].path, "take.mock");
  assert.equal((await client.getParameter(address)).value, value);
  await assert.rejects(client.previewTransaction(added.revision, [{ op: "check_media" }]), { code: "invalid" });
  const saved = await client.transaction(added.revision, edits);
  assert.deepEqual(await client.checkMedia(saved.revision, "take"), {
    revision: saved.revision, items: [{ id: "take", state: "available" }],
  });
  assert.equal((await client.getParameter(address)).value, -9);
  await assert.rejects(client.transaction(added.revision, edits), { code: "conflict" });
  const filter = { id: "media:take" };
  const [retained] = (await client.query("resources", { filter })).items;
  assert.equal(retained.recording, false);
  assert.equal(retained.recording_version, null);
  assert.deepEqual(retained.media_versions.find(item => item.version === retained.version), {
    version: retained.version, duration_seconds: 10, frames: null, sample_rate: null,
  });
  const undone = await client.undo(saved.revision);
  assert.equal((await client.getParameter(address)).value, value);
  assert.equal((await client.checkMedia(undone.revision)).items[0].state, "missing");
  const removed = await client.undo(undone.revision);
  assert.deepEqual(await readFile(project), before);
  const recorded = await client.setParameter(removed.revision, address, -12, 0);
  assert.equal((await client.getParameter(address, 0)).value, -12);
  const clean = await client.undo(recorded.revision);
  await assert.rejects(client.editMedia(clean.revision,
    { action: "add", id: "take", path: "take.mock" }), { code: "invalid" });
  const [unused] = (await client.query("resources", { filter })).items;
  assert.ok(unused.unused && !unused.in_source && unused.versions.includes(retained.version));
  assert.ok(unused.media_versions.some(item => item.version === retained.version && item.duration_seconds === 10));
  const pinned = await client.protectResource(clean.revision, retained.id, true);
  await assert.rejects(client.reuseResource(clean.revision, retained.id), { code: "conflict" });
  await client.reuseResource(pinned.revision, retained.id, { version: retained.version });
  const next = await reopen();
  assert.equal(next.snapshot.status.can_undo, false);
  assert.equal((await next.client.checkMedia(next.snapshot.revision, "take")).items[0].state, "available");
  await next.client.editMedia(next.snapshot.revision, { action: "delete", id: "take" });
  assert.equal((await next.client.query("media")).total, 0);
  assert.deepEqual(await readFile(path), placeholder);
});

test("media queries distinguish sources, shared placements, MIDI and the selection", async t => {
  const { client, snapshot } = await startEngine(t, mediaExample);
  const page = await client.query("media", { filter: { id: "voice" } });
  assert.deepEqual(page.items.map(({ prepared, ...source }) => source), snapshot.document.project.media);
  if ((await client.describe()).tools.some(tool => tool.name === "prepare_media")) {
    assert.equal(page.items[0].prepared, false);
  }
  assert.equal(page.items[0].duration_seconds, 12);
  const { items } = await client.query("clips", { filter: { media_id: "voice" } });
  assert.deepEqual(items.map(c => c.uid), ["lead:take", "double:take"]);
  assert.ok(items.every(c => c.id === "take" && c.pattern === null && c.media.source === "voice"));
  const midi = await client.query("clips", { filter: { media_id: null }, fields: ["pattern", "media"] });
  assert.deepEqual(midi.items, [{ pattern: "count", media: null }]);
  const ctx = await client.getContext({ fields: ["selection"], selection: {
    clip_uids: ["double:take"], range: { start: 2, end: 7 },
  } });
  assert.equal(ctx.revision, page.revision);
  assert.deepEqual(ctx.selection.clip_uids, ["double:take"]);
  assert.deepEqual(ctx.selection.note_ids, []);
});

test("media creation and placement can be previewed together and undone once", async t => {
  const { client, dir, project, snapshot } = await startEngine(t);
  const path = join(dir, "new.mock");
  await writeFile(path, placeholder);
  const original = await readFile(project);
  const { tools } = await client.describe();
  assert.ok(tools.find(tool => tool.name === "edit_media").inputSchema.properties.frames);
  const edits = [
    { op: "edit_media", action: "add", id: "new", path: "new.mock", sample_rate: 48000, frames: 144000 },
    { op: "edit_clip", action: "add", track: "keys", media_id: "new", start: 1,
      offset_frames: 48000, duration_frames: 96000 },
  ];
  const preview = await client.previewTransaction(snapshot.revision, edits);
  assert.deepEqual(await readFile(project), original);
  const clip = preview.project.tracks[0].clips.find(c => c.media?.source === "new");
  assert.equal(clip.media.offset_seconds, 1);
  const saved = await client.transaction(preview.revision, edits);
  const { items } = await client.query("clips", { filter: { media_id: "new" } });
  assert.deepEqual(items.map(c => c.uid), [clip.uid]);
  const sources = await client.query("media", { filter: { id: "new" } });
  assert.equal(sources.items[0].sample_rate, 48000);
  assert.equal(sources.items[0].frames, 144000);
  assert.deepEqual(items[0].source_frames, { start: 48000, end: 144000 });
  const { events } = await client.getChanges({ since: snapshot.cursor, topics: ["media"] });
  assert.ok(events.length);
  assert.ok(!JSON.stringify(events).includes("new.mock"));
  const undo = await client.undo(saved.revision);
  assert.equal(undo.status.can_undo, false);
  assert.deepEqual(await readFile(project), original);
  assert.deepEqual(await readFile(path), placeholder);
});

test("media selection trim is atomic, emits clip IDs, undoes once and survives reopen", async t => {
  const { client, dir, project, snapshot, reopen } = await startEngine(t, mediaExample);
  const original = await readFile(project);
  const path = join(dir, "voice.mock");
  await writeFile(path, placeholder);
  const selection = { tracks: ["lead", "double"], range: { start: 1, end: 7 } };
  const { subscription } = await client.subscribeEvents({ topics: ["project", "clip"] });
  let saved, preview;
  try {
    const plan = await previewTrim(client, selection);
    preview = plan.preview;
    assert.equal(preview.revision, snapshot.revision);
    assert.equal(preview.count, 2);
    assert.deepEqual(await readFile(project), original);
    assert.equal((await client.get()).status.can_undo, false);
    await assert.rejects(client.transaction(preview.revision, [...plan.edits,
      { op: "edit_media", action: "delete", id: "voice" }]), { code: "invalid" });
    assert.deepEqual(await readFile(project), original);
    assert.deepEqual((await client.getChanges({ subscription })).events, []);
    saved = await client.transaction(preview.revision, plan.edits);
    assert.equal(await readFile(project, "utf8"), preview.source);
    const { events } = await client.getChanges({ subscription });
    assert.deepEqual(events.find(e => e.topic === "clip").data.ids, ["lead:take", "double:take"]);
    assert.equal(events.find(e => e.topic === "project").data.revision, saved.revision);
    await assert.rejects(client.transaction(preview.revision, plan.edits), { code: "conflict" });
  } finally {
    await client.unsubscribeEvents(subscription);
  }
  const undone = await client.undo(saved.revision);
  assert.equal(undone.status.can_undo, false);
  assert.deepEqual(await readFile(project), original);
  await client.redo(undone.revision);
  const next = await reopen();
  assert.equal(next.snapshot.status.can_undo, false);
  assert.deepEqual(next.snapshot.document.project, preview.project);
  const { items } = await next.client.query("clips", { filter: { media_id: "voice" } });
  assert.deepEqual(items.map(c => [c.uid, c.start, c.media.offset_seconds, c.media.duration_seconds]),
    [["lead:take", 1, 1.5, 3], ["double:take", 2, 3, 2.5]]);
  const restored = await next.client.transaction(next.snapshot.revision, items.map(c => ({
    op: "edit_clip", action: "trim", track: c.track, clip: c.uid,
    start: c.track === "lead" ? 0 : 2, end: c.track === "lead" ? 8 : 10,
  })));
  assert.deepEqual((await next.client.get()).document.project, snapshot.document.project);
  const back = await next.client.undo(restored.revision);
  assert.equal(back.status.can_undo, false);
  assert.equal(await readFile(project, "utf8"), preview.source);
  assert.deepEqual(await readFile(path), placeholder);
});

test("media split and duplicate share a source and keep independent UIDs", async t => {
  const { client, port, project, dir } = await startEngine(t, mediaExample);
  const original = await readFile(project);
  const path = join(dir, "voice.mock");
  await writeFile(path, placeholder);
  const { stdout } = await promisify(execFile)(process.execPath, [
    join(root, "examples/javascript/media.mjs"), String(port), "split",
  ], { windowsHide: true });
  const { edits, preview } = await previewSplit(client, "lead:take", 4, 12);
  assert.deepEqual(JSON.parse(stdout).edits, edits);
  assert.deepEqual(await readFile(project), original);
  const saved = await client.transaction(preview.revision, edits);
  const { items } = await client.query("clips", { filter: { track: "lead", media_id: "voice" } });
  assert.equal(new Set(items.map(c => c.uid)).size, 3);
  assert.equal(items[0].uid, "lead:take");
  assert.deepEqual(items.map(c => [c.start, c.media.offset_seconds, c.media.duration_seconds]),
    [[0, 1, 2], [4, 3, 2], [12, 1, 2]]);
  const changed = await client.editClip(saved.revision, {
    action: "update", track: "lead", clip: items[2].uid, offset_seconds: 7,
  });
  const left = await client.query("clips", { filter: { uid: "lead:take" } });
  assert.equal(left.items[0].media.offset_seconds, 1);
  const copy = await client.undo(changed.revision);
  const undo = await client.undo(copy.revision);
  assert.equal(undo.status.can_undo, false);
  assert.deepEqual(await readFile(project), original);
  assert.deepEqual(await readFile(path), placeholder);
});

test("media selection fades and split copy gain match the preview and undo in one step", async t => {
  const { client, dir, project } = await startEngine(t, mediaExample);
  const path = join(dir, "voice.mock");
  await writeFile(path, placeholder);
  const original = await readFile(project);
  const selection = { tracks: ["lead", "double"], range: { start: 1, end: 7 } };
  const trim = await previewTrim(client, selection, 0.05);
  assert.equal(trim.preview.count, 4);
  assert.deepEqual(await readFile(project), original);
  const trimmed = await client.transaction(trim.preview.revision, trim.edits);
  assert.equal(await readFile(project, "utf8"), trim.preview.source);
  const uses = await client.query("clips", { filter: { media_id: "voice" } });
  assert.deepEqual(uses.items.map(c => [c.uid, c.start, c.length]), [["lead:take", 1, 6], ["double:take", 2, 5]]);
  for (const { media } of uses.items) {
    assert.equal(media.fade_in_seconds, 0.05);
    assert.equal(media.fade_out_seconds, 0.05);
  }
  assert.equal((await client.undo(trimmed.revision)).status.can_undo, false);
  assert.deepEqual(await readFile(project), original);
  const split = await previewSplit(client, "lead:take", 4, 12, -6);
  assert.deepEqual(await readFile(project), original);
  const saved = await client.transaction(split.preview.revision, split.edits);
  assert.equal(await readFile(project, "utf8"), split.preview.source);
  const copies = await client.query("clips", { filter: { track: "lead", media_id: "voice" } });
  assert.deepEqual(copies.items.map(c => [c.start, c.media.gain_db]), [[0, 0], [4, 0], [12, -6]]);
  const copy = copies.items.find(c => c.start === 12);
  assert.equal(copy.media.gain_db, -6);
  const address = `clip:${copy.uid}:gain_db`;
  const params = await client.query("parameters", { filter: { address } });
  assert.equal(params.items[0].writable, true);
  assert.equal((await client.getParameter(address)).value, -6);
  assert.equal((await client.getParameter("clip:lead:take:gain_db")).value, 0);
  const changed = await client.setParameter(saved.revision, address, -9, 13);
  assert.equal((await client.getParameter(address, 13)).value, -9);
  assert.equal((await client.getParameter(address)).value, -6);
  const points = await client.query("automation", { filter: { address } });
  assert.equal(points.items[0].clip, copy.uid);
  assert.equal(points.items[0].seconds, 0.5);
  const restored = await client.undo(changed.revision);
  assert.equal((await client.undo(restored.revision)).status.can_undo, false);
  assert.deepEqual(await readFile(project), original);
  assert.deepEqual(await readFile(path), placeholder);
});

test("media warp keeps hidden anchors across trim, reopen and pullback", async t => {
  const { client, dir, project, snapshot, reopen } = await startEngine(t, mediaExample);
  const path = join(dir, "voice.mock");
  await writeFile(path, placeholder);
  const clip = "lead:take";
  const target = { action: "trim", track: "lead", clip };
  const { edits, preview } = await previewWarp(client, clip, 5);
  assert.equal(preview.revision, snapshot.revision);
  assert.equal(await readFile(project, "utf8"), snapshot.document.source);
  const saved = await client.transaction(preview.revision, edits);
  assert.equal(await readFile(project, "utf8"), preview.source);
  const moved = await previewWarp(client, clip, 6);
  assert.equal(moved.edits[1].warp_edit.action, "update");
  const updated = await client.transaction(moved.preview.revision, moved.edits);
  assert.equal((await client.convertTime({ clip, source_seconds: 3 })).beat, 6);
  const undone = await client.undo(updated.revision);
  assert.equal(await readFile(project, "utf8"), preview.source);
  await assert.rejects(client.transaction(saved.revision, moved.edits), { code: "conflict" });
  const cut = await client.editClip(undone.revision, { ...target, start: 6, end: 10 });
  assert.equal(cut.revision, undone.revision + 1);
  const trimmed = await readFile(project);
  const next = await reopen();
  const { value } = await next.client.getParameter("clip:lead:take:warp");
  assert.ok(value.some(p => p.id === "midpoint" && p.seconds < 0 && p.source_seconds < 0));
  await assert.rejects(next.client.convertTime({ clip, source_seconds: 3 }), { code: "invalid" });
  const restored = await next.client.editClip(next.snapshot.revision, { ...target, start: 0, end: 12 });
  for (const [beat, source] of [[0, 1], [2.5, 2], [5, 3], [8.5, 4], [12, 5]]) {
    const point = await next.client.convertTime({ clip, beat });
    assert.equal(point.source_frame, null);
    assert.ok(Math.abs(point.source_seconds - source) < 1e-9);
    const inverse = await next.client.convertTime({ clip, source_seconds: source });
    assert.ok(Math.abs(inverse.beat - beat) < 1e-9);
  }
  assert.equal((await next.client.undo(restored.revision)).status.can_undo, false);
  assert.deepEqual(await readFile(project), trimmed);
  assert.deepEqual(await readFile(path), placeholder);
});

test("one time-map edit converts position and restores both curves on undo", async t => {
  const { client, snapshot, project } = await startEngine(t);
  const before = await readFile(project);
  assert.deepEqual(snapshot.midi_ports.ports, []);
  const edits = [{ op: "edit_time_map", changes: [
    { action: "add", id: "six", bar: 2, meter: [6, 8] },
    { action: "add", id: "rise", bar: 3, tempo: 135, curve: "linear" },
  ] }];
  const preview = await client.previewTransaction(snapshot.revision, edits);
  assert.equal(preview.project.time_map.tempos[0].quarter, 7);
  assert.deepEqual(await readFile(project), before);
  const commit = await client.transaction(snapshot.revision, edits);
  const pos = await client.convertTime({ bar: 2, beat_in_bar: 3, sample_rate: 44100 });
  assert.equal(pos.revision, commit.revision);
  assert.equal(pos.quarter, 5);
  assert.equal(pos.beat, 6);
  const roundtrip = await client.convertTime({ frame: pos.frame, sample_rate: pos.sample_rate });
  assert.ok(Math.abs(roundtrip.seconds - pos.seconds) <= 1 / pos.sample_rate);
  assert.deepEqual(roundtrip.meter, [6, 8]);
  await client.undo(commit.revision);
  assert.deepEqual(await readFile(project), before);
});

test("project ID is shared across context, preview, action and undo", async t => {
  const { client, snapshot, project } = await startEngine(t);
  const original = await readFile(project);
  const { revision, project: context } = await client.getContext({ fields: ["project"] });
  assert.equal(context.id, snapshot.document.project.id);
  assert.equal(context.id_persisted, false);
  const preview = await client.previewTransaction(revision, [{ op: "persist_project_id" }]);
  assert.equal(preview.project.id, context.id);
  assert.equal(preview.project.id_persisted, true);
  assert.deepEqual(await readFile(project), original);
  const saved = await client.executeAction("velto.persist_project_id", { revision });
  assert.equal(await readFile(project, "utf8"), preview.source);
  await client.undo(saved.revision);
  assert.deepEqual((await client.get()).document.project, snapshot.document.project);
  assert.deepEqual(await readFile(project), original);
});

test("headless preview, atomic edits, conflict, events and shared undo", async t => {
  const { client, port, project, snapshot } = await startEngine(t);
  const { revision, document } = snapshot;
  const original = await readFile(project);
  const { stdout } = await promisify(execFile)(process.execPath, [
    join(root, "examples/javascript/preview.mjs"), String(port), "100",
  ], { windowsHide: true });
  const example = JSON.parse(stdout);
  assert.equal(example.revision, revision);
  const velocity = example.note.velocity === 100 ? 99 : 100;
  const { note, edits } = await previewNote(client, velocity);
  edits.push({ op: "set_tempo", tempo: 125 });
  const preview = await client.previewTransaction(revision, edits);
  assert.equal(preview.preview, true);
  assert.equal(preview.project.tempo, 125);
  assert.equal(preview.revision, revision);
  assert.deepEqual(await readFile(project), original);
  assert.equal((await client.get()).status.can_undo, false);

  const { subscription, cursor } = await client.subscribeEvents({ topics: ["project"] });
  try {
    await assert.rejects(client.transaction(revision, [...edits, { op: "set_tempo", tempo: -1 }]),
      { code: "invalid", revision });
    assert.deepEqual(await readFile(project), original);
    const commit = await client.transaction(revision, edits);
    assert.equal(commit.preview, false);
    assert.equal(commit.count, 2);
    assert.equal(commit.revision, revision + 1);
    assert.equal(await readFile(project, "utf8"), preview.source);
    const page = await client.query("notes", { filter: { id: note.id }, fields: ["velocity"] });
    assert.deepEqual(page.items, [{ velocity }]);
    await assert.rejects(client.transaction(revision, edits), error =>
      error instanceof VeltoError && error.code === "conflict" && error.revision === commit.revision);
    const changes = await client.getChanges({ subscription });
    assert.equal(changes.truncated, false);
    assert.deepEqual(changes.events.map(event => event.data.revision), [commit.revision]);
    assert.deepEqual((await client.getChanges({ subscription })).events, []);
    assert.deepEqual((await client.getChanges({ since: cursor, topics: ["project"] })).events, changes.events);
    const undo = await client.undo(commit.revision);
    assert.equal(undo.status.can_undo, false);
    assert.equal(undo.status.can_redo, true);
    assert.deepEqual(await readFile(project), original);
    const redo = await client.redo(undo.revision);
    assert.equal((await client.get()).document.source, preview.source);
    await client.undo(redo.revision);
    assert.equal((await client.get()).document.source, document.source);
  } finally {
    assert.deepEqual(await client.unsubscribeEvents(subscription), { released: subscription });
  }
  await assert.rejects(client.getChanges({ subscription }), { code: "invalid" });
});

test("discover and invoke actions, inspect selected notes and cancel pending jobs", async t => {
  const { client, snapshot } = await startEngine(t, { withWorker: true });
  const id = "user.probe";
  const [capabilities, catalog, info, status, page] = await Promise.all([
    client.listCapabilities(), client.listActions(), client.describeAction(id),
    client.executeAction("velto.status"), client.query("notes", { offset: 1, limit: 1 }),
  ]);
  assert.ok(capabilities.workers.includes("python"));
  assert.equal(catalog.error, null);
  assert.deepEqual(catalog.actions.find(action => action.id === id), info);
  assert.equal(info.kind, "script");
  assert.equal(info.inputSchema.properties.wait.type, "boolean");
  assert.equal(status.revision, snapshot.revision);
  assert.equal(page.offset, 1);
  assert.ok(page.total > page.items.length);
  const [note] = page.items;
  const selection = { track: note.track, clip: note.clip, note_ids: [note.id] };
  const ctx = await client.getContext({ fields: ["selection", "ui"], selection });
  assert.equal(ctx.ui, null);
  assert.equal(ctx.revision, page.revision);
  assert.deepEqual(ctx.selection.notes, [note]);
  assert.ok(!("project" in ctx));
  const options = { selection, revision: page.revision };
  const { cursor } = await client.getChanges();
  await assert.rejects(client.executeAction(id), { code: "unavailable" });
  await assert.rejects(client.executeAction("user.missing"), { code: "denied" });
  const start = await client.executeAction(id, options);
  assert.equal(start.state, "running");
  const task = await client.waitForAction(start.job);
  assert.equal(task.state, "completed", task.error);
  assert.deepEqual(task.logs, ["Read selection"]);
  assert.equal(task.result, note.id);
  const pending = await client.executeAction(id, { ...options, arguments: { wait: true } });
  assert.equal((await client.getActionsStatus(pending.job)).tasks[0].state, "running");
  assert.equal((await client.cancelAction(pending.job)).state, "cancelled");
  assert.equal((await client.waitForAction(pending.job)).state, "cancelled");
  assert.equal((await client.getActionsStatus()).tasks.length, 2);
  const { events } = await client.getChanges({ since: cursor, topics: ["action"] });
  const completed = events.find(event => event.data.job === start.job && event.data.state === "completed");
  assert.equal(completed.source, "node");
  assert.equal(completed.origin, id);
  assert.equal(completed.operation, "execute_action");
  assert.equal(completed.change_id, start.change_id);
  assert.equal((await client.get()).revision, page.revision);
});

test("filter by occurrence and tap in an isolated client window", async t => {
  const { client, snapshot, project } = await startEngine(t);
  const { revision } = snapshot;
  const original = await readFile(project);
  const [first] = (await client.query("notes", { limit: 1 })).items;
  const selection = {
    tracks: [first.track], clip_uids: [first.clip_uid],
    range: { start: first.project_start, end: first.project_start + first.length },
  };
  const page = await client.query("notes", { filter: selection });
  const ctx = await client.getContext({ selection, fields: ["selection"] });
  assert.deepEqual(ctx.selection.note_ids, page.items.map(note => note.id));
  assert.ok(ctx.selection.note_ids.includes(first.id));
  assert.deepEqual(snapshot.status.exports, []);
  const options = { window: "node-editor", revision };
  let estimate;
  for (let i = 0; i < 5; i++) {
    estimate = await client.executeAction("velto.tap_tempo", {
      ...options, input: { source: "client", time_us: i * 500000 },
    });
  }
  assert.equal(estimate.bpm, 120);
  assert.equal(estimate.count, 5);
  assert.deepEqual(await readFile(project), original);
  const applied = await client.executeAction("velto.tap_tempo", {
    ...options, arguments: { mode: "apply", last_time_us: estimate.last_time_us },
  });
  assert.equal(applied.revision, revision + 1);
  await client.undo(applied.revision);
  assert.deepEqual(await readFile(project), original);
});

test("curve import with a transform previews, commits and undoes in one step", async t => {
  const { client, project, snapshot } = await startEngine(t);
  const original = await readFile(project);
  const target = "midi:keys:1:cc:11";
  const preview = await client.previewCurveImport({
    input: { format: "points", points: [[0, 0], [1, 1]] },
    options: { start: 1, length: 4 },
    targets: [{ target, from: 20, to: 120 }],
  });
  const { revision, paths, changes } = preview;
  assert.equal(revision, snapshot.revision);
  const { text } = await client.exportCurve({ source: paths[0].source, format: "preset" });
  const brush = await client.previewCurveImport({ input: { format: "preset", text } });
  assert.deepEqual(brush.paths[0].source.points, paths[0].source.points);
  const transformed = await client.previewCurveTransform({
    kind: "quantize", points: [{ id: "p", x: 1.1, y: 0.49 }],
    y: { grid: { kind: "levels", min: 0, max: 1, count: 3 } },
  });
  assert.deepEqual(transformed.points, [{ id: "p", x: 1.1, y: 0.5 }]);
  const { instance: { id } } = changes.find(c => c.action === "add_instance");
  changes.push(
    { action: "set_chain", id, chain: [{ id: "flip", enabled: true, effect: { op: "invert" } }] },
    { action: "save_preset", id, preset: "mirror" },
  );
  const edits = [{ op: "edit_curves", changes }];
  await client.previewTransaction(revision, edits);
  assert.deepEqual(await readFile(project), original);
  const saved = await client.transaction(revision, edits);
  assert.equal((await client.sampleCurve(target, { beat: 1 })).value, 120);
  assert.equal((await client.query("curve_presets")).items[0].id, "mirror");
  await assert.rejects(client.transaction(revision, edits), { code: "conflict" });
  await client.undo(saved.revision);
  assert.deepEqual(await readFile(project), original);
});
