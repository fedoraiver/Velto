import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { copyFile, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, toNamespacedPath } from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { previewNote } from "../../examples/javascript/preview.mjs";
import { connect, VeltoError } from "./index.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
const engine = join(root, "target/debug", process.platform === "win32" ? "velto-engine.exe" : "velto-engine");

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

async function startEngine(t, withWorker = false) {
  const dir = await mkdtemp(join(await realpath(tmpdir()), "velto-js-"));
  const project = join(dir, "copy.velto");
  const settings = join(dir, "settings.json");
  let client, child, closed;
  t.after(async () => {
    client?.close();
    child?.kill();
    await closed;
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  });
  await copyFile(join(root, "examples/Sketch.velto"), project);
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
  return { client, port, project, snapshot };
}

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
  const { client, snapshot } = await startEngine(t, true);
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
