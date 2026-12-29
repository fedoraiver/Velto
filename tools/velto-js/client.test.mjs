import assert from "node:assert/strict";
import test from "node:test";
import { connect } from "./index.mjs";
import { previewSplit, previewTrim, previewWarp } from "../../examples/javascript/media.mjs";

// Control reply timing without opening a port or contacting an existing session.
async function socketFixture(t, options) {
  const original = globalThis.WebSocket;
  t.after(() => { globalThis.WebSocket = original; });
  let socket;
  globalThis.WebSocket = class {
    sent = [];
    constructor(url) {
      socket = this;
      this.url = url;
      queueMicrotask(() => this.onopen());
    }
    send(text) { this.sent.push(JSON.parse(text)); }
    close() { this.closed = true; }
    reply(data) { this.onmessage({ data }); }
  };
  const client = await connect(options);
  return { client, socket };
}

test("keymap reads preview presets and look up ordered bindings without writing", async t => {
  const { client, socket } = await socketFixture(t);
  const row = {
    id: "inspect", key: "Ctrl+K Ctrl+I", command: "user.uninstalled", when: "panel == piano",
    args: { item: "selection" }, trigger: "press", priority: 0, enabled: true, physical: false,
    label: "", color: null,
  };
  const other = { ...row, id: "inspect-fallback", when: "", priority: -1 };
  const preset = { schema: 1, id: "custom", name: "Custom", version: 2, platform: "", reference: "",
    keys: [row, other] };
  const { keys, ...catalogEntry } = preset;
  const preview = {
    keys, added: ["inspect", "inspect-fallback"], changed: [], removed: ["factory"],
    conflicts: [{ binding: "inspect", other: "inspect-fallback", reason: "conditional" }],
    sources: { inspect: "custom", "inspect-fallback": "custom" },
  };
  const common = {
    settings_version: "settings-a", active: "velto", keep_switches: false, preset,
    presets: [{ ...catalogEntry, base: null, builtin: false }],
  };
  for (const [options, matches] of [
    [{ preset, keep_switches: false, flatten: true }, keys],
    [{ id: "custom", key: "control+k CONTROL+i" }, keys],
    [{ id: "custom", command: "user.uninstalled", binding: "inspect" }, [row]],
    [{ id: "custom", command: "user.missing" }, []],
  ]) {
    const result = { ...common, preview: { ...preview, keys: matches }, unavailable: matches.map(row => row.id) };
    const pending = client.getKeymaps(options);
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(socket.sent.shift(), { op: "get_keymaps", ...options });
    socket.reply(JSON.stringify({ ok: true, result }));
    assert.deepEqual(await pending, result);
  }
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("keymap writes keep stable IDs, explicit clears and the caller's settings version", async t => {
  const { client, socket } = await socketFixture(t);
  const row = { id: "inspect", key: "Ctrl+K Ctrl+I", command: "user.uninstalled", when: "panel == piano" };
  const preset = { schema: 1, id: "custom", version: 1, name: "Custom", keys: [row] };
  await assert.rejects(client.setKeymap(null, { action: "replace", keys: [] }), TypeError);
  await assert.rejects(client.setKeymap("", { action: "replace", keys: [] }), TypeError);
  assert.deepEqual(socket.sent, []);

  const rejected = client.setKeymap("stale", { action: "replace", keys: [] });
  await Promise.resolve();
  assert.deepEqual(socket.sent.shift(), {
    op: "set_keymap", settings_version: "stale", change: { action: "replace", keys: [] },
  });
  socket.reply('{"ok":false,"code":"conflict","error":"Settings changed.","revision":8}');
  await assert.rejects(rejected, { code: "conflict", message: "Settings changed.", revision: 8 });

  const read = client.getKeymaps();
  await Promise.resolve();
  assert.deepEqual(socket.sent.shift(), { op: "get_keymaps" });
  socket.reply(JSON.stringify({ ok: true, result: {
    settings_version: "settings-a", active: "velto", keep_switches: true, unavailable: [],
    presets: [{ schema: 1, id: "velto", name: "Velto", version: 1, platform: "", reference: "",
      base: null, builtin: true }],
    preset: { schema: 1, id: "velto", name: "Velto", version: 1, platform: "", reference: "", keys: [] },
    preview: { keys: [], added: [], changed: [], removed: [], conflicts: [], sources: {} },
  } }));
  let settings = await read;
  for (const [change, result] of [
    [{ action: "save", preset }, { settings_version: "settings-b", active: "velto" }],
    [{ action: "clone", id: "custom", new_id: "copy", name: "Copy", inherit: false },
      { settings_version: "settings-c", active: "velto" }],
    [{ action: "rename", id: "copy", name: "Alternate" }, { settings_version: "settings-d", active: "velto" }],
    [{ action: "switch", id: "custom", keep_switches: false }, { settings_version: "settings-e", active: "custom" }],
    [{ action: "replace", keys: [] }, { settings_version: "settings-f", active: "custom" }],
    [{ action: "reset", binding: row.id }, { settings_version: "settings-g", active: "custom" }],
    [{ action: "reset" }, { settings_version: "settings-h", active: "custom" }],
    [{ action: "switch", id: "fl_studio", scope: "mouse" },
      { settings_version: "settings-i", active: "custom", active_mouse: "fl_studio" }],
    [{ action: "replace_mouse", mouse: [] },
      { settings_version: "settings-j", active: "custom", active_mouse: "fl_studio" }],
    [{ action: "reset", binding: "insert", scope: "mouse" },
      { settings_version: "settings-k", active: "custom", active_mouse: "fl_studio" }],
  ]) {
    const pending = client.setKeymap(settings.settings_version, change);
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(socket.sent.shift(), { op: "set_keymap", settings_version: settings.settings_version, change });
    socket.reply(JSON.stringify({ ok: true, result }));
    settings = await pending;
    assert.deepEqual(settings, result);
  }
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("capture arguments at call time and serialize replies even after an engine error", async t => {
  const { client, socket } = await socketFixture(t);
  assert.equal(socket.url, "ws://127.0.0.1:47351/v1");
  const first = client.get();
  const fields = ["id"];
  const second = client.query("notes", { fields });
  fields.push("velocity");
  await Promise.resolve();
  assert.deepEqual(socket.sent, [{ op: "get" }]);
  socket.reply('{"ok":false,"code":"invalid","error":"Example","revision":2}');
  await assert.rejects(first, { code: "invalid", message: "Example", revision: 2 });
  assert.deepEqual(socket.sent[1], { op: "query", entity: "notes", fields: ["id"] });
  socket.reply('{"ok":true,"result":{"items":[]}}');
  assert.deepEqual(await second, { items: [] });
  client.close();
  client.close();
  await assert.rejects(client.get(), { code: "closed" });
});

for (const code of ["timeout", "transport", "protocol", "closed"]) {
  test(`${code} rejects pending and queued requests without replay`, async t => {
    const { client, socket } = await socketFixture(t, { timeoutMs: 50 });
    const requests = [client.get(), client.undo(1)];
    await Promise.resolve();
    if (code === "transport") socket.onclose();
    if (code === "protocol") socket.reply("invalid JSON");
    if (code === "closed") client.close();
    await Promise.all(requests.map(request => assert.rejects(request, { code })));
    assert.ok(socket.closed);
    assert.deepEqual(socket.sent, [{ op: "get" }]);
  });
}

test("invalid local inputs cannot change the endpoint, operation or revision guard", async t => {
  const { client, socket } = await socketFixture(t);
  await assert.rejects(connect({ port: "47351/other" }), RangeError);
  await assert.rejects(connect({ timeoutMs: 0 }), RangeError);
  await assert.rejects(client.getContext({ op: "undo", revision: 1 }), TypeError);
  await assert.rejects(client.editMedia(1, { op: "undo" }), TypeError);
  await assert.rejects(client.consolidate(1, { op: "undo" }), TypeError);
  await assert.rejects(client.editClip(1, { toJSON() { return { op: "undo" }; } }), TypeError);
  await assert.rejects(client.setParameter(1, "clip:lead:take:gain_db", Infinity), TypeError);
  await assert.rejects(client.executeAction("velto.undo", { revision: NaN }), TypeError);
  await assert.rejects(client.waitForAction(undefined), RangeError);
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("recording requests preserve the chosen clock, connection and take ID", async t => {
  const { client, socket } = await socketFixture(t);
  const base = { project_id: "copy", revision: 8, track: "lead", input: "device" };
  const start = { ...base, action: "start", count_in_beats: 4, beat: 1, punch: { start: 2, end: 6 } };
  const follow = { project_id: "copy", revision: 8, targets: [{ track: "lead", clip_uid: "lead:guide" }],
    action: "start", count_in_beats: 2, follow_transport: true };
  const input = { armed: true, track: "lead", input: "device", monitor: false };
  const release = { action: "note_off", source: "keyboard", window: "panel", trigger_id: "press" };
  const cancel = { action: "cancel", take_id: "mic001" };
  for (const [call, expected, result] of [
    [() => client.setAudioInput(input), { op: "set_audio_input", ...input }, { armed_track: "lead", monitoring: false }],
    [() => client.audioRecording(start), { op: "audio_recording", ...start }, { take_id: "mic001", count_in_remaining: 4 }],
    [() => client.audioRecording(cancel), { op: "audio_recording", ...cancel }, { cancelled: true, take_id: "mic001" }],
    [() => client.midiRecording(follow), { op: "midi_recording", ...follow }, { active: true, waiting: true, take_id: 1 }],
    [() => client.midiInput(release), { op: "midi_input", ...release }, { released: 1 }],
  ]) {
    const reply = call();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(socket.sent.shift(), expected);
    socket.reply(JSON.stringify({ ok: true, result }));
    assert.deepEqual(await reply, result);
  }
  await assert.rejects(client.audioRecording({ ...start, op: "undo" }), TypeError);
  await assert.rejects(client.midiRecording({ ...follow, count_in_beats: NaN }), TypeError);
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("media page requests pin both revision and preparation generation", async t => {
  const { client, socket } = await socketFixture(t);
  const range = { clip_uid: "lead:take", start: 1, end: 4, columns: 1600, offset: 1024,
    limit: 576, media_generation: 3 };
  const page = client.readMediaPeaks(8, { ...range, revision: 99 });
  await Promise.resolve();
  assert.deepEqual(socket.sent.shift(), { op: "read_media_peaks", revision: 8, ...range });
  socket.reply('{"ok":false,"code":"conflict","error":"Stale media generation","revision":8}');
  await assert.rejects(page, { code: "conflict", revision: 8 });
  await assert.rejects(client.readMediaPeaks(8, { ...range, op: "undo" }), TypeError);
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("collect_project previews and confirms only the reviewed folder and revision", async t => {
  const { client, socket } = await socketFixture(t);
  const path = "Road copy", revision = 9;
  const plan = { path, revision, preview_id: "plan", project: "Road copy/project.velto",
    created: false, files: [], media_bytes: 0 };
  const preview = client.collectProject(revision, { path, revision: 0 });
  await Promise.resolve();
  assert.deepEqual(socket.sent.shift(), { op: "collect_project", path, revision });
  socket.reply(JSON.stringify({ ok: true, result: plan }));
  const { preview_id } = await preview;
  const commit = client.collectProject(revision, { path, preview_id });
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(socket.sent.shift(), { op: "collect_project", path, revision, preview_id });
  socket.reply(JSON.stringify({ ok: true, result: { ...plan, created: true, project_id: "p_new" } }));
  assert.equal((await commit).project_id, "p_new");
  await assert.rejects(client.collectProject(revision, { op: "undo", path }), TypeError);
  client.close();
});

test("media preparation uses the declared path and keeps session and clip state separate", async t => {
  const { client, socket } = await socketFixture(t);
  const source = { id: "voice", path: "takes/./Lead Part.mock", prepared: false };
  const fingerprint = "a9".repeat(32);
  const exchange = async (promise, request, result) => {
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(socket.sent.shift(), request);
    socket.reply(JSON.stringify({ ok: true, result }));
    assert.deepEqual(await promise, result);
    return promise;
  };
  const catalog = await exchange(client.describe(), { op: "describe" }, { tools: [{ name: "prepare_media" }] });
  assert.ok(catalog.tools.some(tool => tool.name === "prepare_media"));
  const fields = ["id", "path", "prepared"];
  const { revision, items: [row] } = await exchange(client.query("media", { fields }),
    { op: "query", entity: "media", fields }, { revision: 7, items: [source] });
  const load = { action: "load", id: row.id, path: row.path, fingerprint };
  const result = { revision, id: source.id, prepared: true, frames: 120, sample_rate: 48000, fingerprint };
  await exchange(client.prepareMedia(revision, { ...load, revision: 99 }),
    { op: "prepare_media", ...load, revision }, result);
  assert.equal(row.prepared, false);
  const columns = ["uid", "unsupported_processing"];
  await exchange(client.query("clips", { fields: columns }), { op: "query", entity: "clips", fields: columns },
    { revision, items: [
      { uid: "lead:take", unsupported_processing: ["pitch_shift", "time_stretch", "warp"] },
      { uid: "double:take", unsupported_processing: [] },
      { uid: "keys:notes", unsupported_processing: null },
    ] });
  const unload = { action: "unload", id: source.id };
  await exchange(client.prepareMedia(revision, unload),
    { op: "prepare_media", ...unload, revision }, { revision, id: source.id, prepared: false });
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("media preparation propagates denials without retrying or changing authority", async t => {
  const { client, socket } = await socketFixture(t);
  const load = { action: "load", id: "take", path: "outside.mock" };
  await assert.rejects(client.prepareMedia(3, { ...load, op: "edit_media" }), TypeError);
  const denied = client.prepareMedia(3, load);
  await Promise.resolve();
  socket.reply(JSON.stringify({ ok: false, code: "denied", error: "Directory not authorized", revision: 3 }));
  await assert.rejects(denied, { code: "denied", message: "Directory not authorized", revision: 3 });
  assert.deepEqual(socket.sent, [{ op: "prepare_media", revision: 3, ...load }]);
  client.close();
});

test("media commands keep the outer revision, frame units and parameter timestamp", async t => {
  const { client, socket } = await socketFixture(t);
  const source = { action: "add", id: "voice", path: "voice.mock", sample_rate: 48000, frames: 96000 };
  const placement = { action: "add", track: "lead", media_id: "voice", offset_frames: 0, duration_frames: 48000 };
  const address = "clip:lead:take:gain_db";
  const calls = [
    client.editMedia(1, { ...source, revision: 99 }),
    client.consolidate(2, { clips: ["lead:take"], start: 1, end: 5, path: "joined.wav", revision: 99 }),
    client.freezeTrack(2, { track: "keys", path: "keys.wav", sample_rate: 44100, revision: 99 }),
    client.thawTrack(3, "keys"),
    client.editClip(2, { ...placement, revision: 99 }),
    client.setParameter(3, address, -3, 0),
    client.checkMedia(4, "voice"),
  ];
  for (const call of calls) {
    await new Promise(resolve => setImmediate(resolve));
    socket.reply('{"ok":true,"result":{}}');
    await call;
  }
  assert.deepEqual(socket.sent, [
    { op: "edit_media", ...source, revision: 1 },
    { op: "consolidate", clips: ["lead:take"], start: 1, end: 5, path: "joined.wav", revision: 2 },
    { op: "freeze_track", track: "keys", path: "keys.wav", sample_rate: 44100, revision: 2 },
    { op: "thaw_track", revision: 3, track: "keys" },
    { op: "edit_clip", ...placement, revision: 2 },
    { op: "set_parameter", revision: 3, address, value: -3, record_at: 0 },
    { op: "check_media", revision: 4, id: "voice" },
  ]);
  client.close();
});

test("media scripts preview the selected trims and fades or a split and gain on the copy", async () => {
  const selection = { range: { start: 1, end: 7 }, clip_uids: ["lead:take", "double:take", "lead:guide"] };
  const clips = [
    { track: "lead", uid: "lead:take", start: 0, length: 8, media: { source: "voice" } },
    { track: "double", uid: "double:take", start: 2, length: 8, media: { source: "voice" } },
    { track: "lead", uid: "lead:guide", start: 0, length: 4, media: null },
  ];
  const properties = { gain_db: {}, fade_in_seconds: {}, fade_out_seconds: {} };
  const previews = [];
  const client = {
    async describe() { return { tools: [{ name: "edit_clip", inputSchema: { properties } }] }; },
    async getContext() { return { revision: 8, selection }; },
    async query(entity, { filter }) {
      assert.equal(entity, "clips");
      return { revision: 8, items: clips.filter(c => filter.uid === c.uid || filter.clip_uids?.includes(c.uid)) };
    },
    async previewTransaction(revision, edits) {
      assert.equal(revision, 8);
      previews.push(edits);
      return { revision, changed: true };
    },
  };
  await previewTrim(client, selection, 0.05);
  await previewSplit(client, "lead:take", 4, 12, -6);
  const lead = { op: "edit_clip", track: "lead", clip: "lead:take" };
  const double = { op: "edit_clip", track: "double", clip: "double:take" };
  const fades = { action: "update", fade_in_seconds: 0.05, fade_out_seconds: 0.05 };
  assert.deepEqual(previews, [
    [{ ...lead, action: "trim", start: 1, end: 7 }, { ...lead, ...fades },
      { ...double, action: "trim", start: 2, end: 7 }, { ...double, ...fades }],
    [{ ...lead, action: "split", at: 4 }, { ...lead, action: "duplicate", start: 12, gain_db: -6 }],
  ]);
  delete properties.gain_db;
  await assert.rejects(previewSplit(client, "lead:take", 4, 12, -6), /edit_clip.gain_db/);
  client.query = async () => ({ revision: 9, items: clips });
  await assert.rejects(previewTrim(client, selection), { code: "conflict", revision: 9 });
  assert.equal(previews.length, 2);
});

test("meter grouping edits send the initial and later signatures in one revision", async t => {
  const { client, socket } = await socketFixture(t);
  const initial_meter = { meter: [7, 8], groups: [2, 2, 3], accents: [3, 2, 2] };
  const changes = [{ action: "add", id: "compound", bar: 3, meter: [6, 8], groups: [3, 3] }];
  const write = client.editTimeMap(8, { initial_meter, changes });
  await Promise.resolve();
  assert.deepEqual(socket.sent[0], { op: "edit_time_map", revision: 8, initial_meter, changes });
  socket.reply('{"ok":true,"result":{"revision":9}}');
  assert.equal((await write).revision, 9);
  client.close();
});

test("warp requests distinguish absolute source frames from output seconds", async t => {
  const { client, socket } = await socketFixture(t);
  const clip = "lead:take";
  const position = { clip, source_frame: 96000, sample_rate: 44100 };
  const read = client.convertTime(position);
  await Promise.resolve();
  assert.deepEqual(socket.sent[0], { op: "convert_time", ...position });
  socket.reply('{"ok":true,"result":{"revision":3,"local_seconds":1.5,"source_sample_rate":48000}}');
  const { revision, local_seconds } = await read;
  const placement = { action: "update", track: "lead", clip, pitch_semitones: -3,
    warp_edit: { action: "add", id: "hit", seconds: local_seconds, source_frame: position.source_frame } };
  const write = client.editClip(revision, placement);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(socket.sent[1], { op: "edit_clip", revision, ...placement });
  socket.reply('{"ok":true,"result":{"revision":4}}');
  assert.equal((await write).revision, 4);
  client.close();
});

test("warp preview edits the requested UID and reuses the midpoint ID", async () => {
  const properties = { pitch_semitones: {}, stretch_ratio: {}, warp_edit: {} };
  const uid = "lead:take";
  const warp = [];
  const client = {
    async describe() { return { tools: [{ name: "edit_clip", inputSchema: { properties } }] }; },
    async query(entity, { filter }) {
      assert.equal(entity, "clips");
      assert.deepEqual(filter, { uid });
      return { revision: 7, items: [{ track: "moved", uid, media: { duration_seconds: 4, warp } }] };
    },
    async previewTransaction(revision, edits) {
      assert.equal(revision, 7);
      return { revision, edits };
    },
  };
  const target = { op: "edit_clip", track: "moved", clip: uid, action: "update" };
  for (const action of ["add", "update"]) {
    const { preview } = await previewWarp(client, uid, 5);
    assert.deepEqual(preview.edits, [
      { ...target, stretch_ratio: 1.5, pitch_semitones: -3 },
      { ...target, warp_edit: { action, id: "midpoint", beat: 5, source_seconds: 2 } },
    ]);
    warp.push({ id: "midpoint" });
  }
  delete properties.warp_edit;
  await assert.rejects(previewWarp(client, uid, 5), /edit_clip.warp_edit/);
});

test("parameter reads distinguish base values and beat zero", async t => {
  const { client, socket } = await socketFixture(t);
  const address = "track:keys:gain";
  const base = client.getParameter(address);
  const first = client.getParameter(address, 0);
  await Promise.resolve();
  assert.deepEqual(socket.sent, [{ op: "get_parameter", address }]);
  socket.reply('{"ok":true,"result":{"value":-6}}');
  assert.equal((await base).value, -6);
  await Promise.resolve();
  assert.deepEqual(socket.sent[1], { op: "get_parameter", address, beat: 0 });
  socket.reply('{"ok":true,"result":{"value":-12}}');
  assert.equal((await first).value, -12);
  await assert.rejects(client.getParameter(address, NaN), TypeError);
  client.close();
});

test("curve samples preserve the note occurrence or project beat", async t => {
  const { client, socket } = await socketFixture(t);
  for (const [address, position] of [
    ["track:keys:velocity", { note_id: "keys:verse:start" }],
    ["midi:keys:1:cc:1", { beat: 0 }],
  ]) {
    const sample = client.sampleCurve(address, position);
    await Promise.resolve();
    assert.deepEqual(socket.sent.at(-1), { op: "sample_curve", address, ...position });
    socket.reply('{"ok":true,"result":{"value":110}}');
    assert.equal((await sample).value, 110);
  }
  client.close();
});

test("structured plugin edits forward version, binding and stable IDs", async t => {
  const { client, socket } = await socketFixture(t);
  const edit = { address: "plugin:fx:modules.order", version: 1, binding_id: "test",
    change: { action: "move_item", id: "a", position: 0 } };
  const reply = client.editPluginParameter(8, { ...edit, revision: 1, op: "other" });
  await Promise.resolve();
  assert.deepEqual(socket.sent, [{ op: "edit_plugin_parameter", revision: 8, ...edit }]);
  socket.reply('{"ok":true,"result":{"revision":9,"count":1}}');
  assert.equal((await reply).revision, 9);
  client.close();
});

test("plugin catalog reads preserve identity for all formats without scanning", async t => {
  const { client, socket } = await socketFixture(t);
  const page = client.listPlugins();
  await Promise.resolve();
  assert.deepEqual(socket.sent, [{ op: "list_plugins" }]);
  const result = { busy: false, discovered: true, error: null, modules: [
    { format: "vst3", classes: [{ cid: "A".repeat(32), plugin_id: "vst3_" + "A".repeat(32) }] },
    { format: "clap", classes: [{ cid: "org.example.Fx", plugin_id: "clap_" + "0".repeat(64) }] },
    { format: "vst2", fingerprint: "1".repeat(64),
      classes: [{ cid: "F123ABCD", plugin_id: "vst2_F123ABCD" }] },
  ] };
  socket.reply(JSON.stringify({ ok: true, result }));
  assert.deepEqual(await page, result);
  assert.equal(client.scanPlugin, undefined);
  client.close();
});

test("host status is read-only and needs no desktop identity", async t => {
  const { client, socket } = await socketFixture(t);
  const page = client.listPluginHosts();
  await Promise.resolve();
  assert.deepEqual(socket.sent, [{ op: "list_plugin_hosts" }]);
  const result = { revision: 42, available: true, busy: false, hosts: [], retired_misses: 3,
    formats: { vst3: false, clap: true, vst2: true },
    format_diagnostics: { vst3: "Bridge missing", clap: null, vst2: null },
    error: "Worker stopped", failed: [{ generation: 7, track: "keys", instances: ["fx"],
      latency_frames: 1024, fallback: "dry" }] };
  socket.reply(JSON.stringify({ ok: true, result }));
  assert.deepEqual(await page, result);
  assert.equal(client.controlPluginHost, undefined);
  assert.equal(client.controlPluginEditor, undefined);
  client.close();
});

test("instrument parts reuse the same revision, instance and transaction commands", async t => {
  const { client, socket } = await socketFixture(t);
  const parts = [
    { id: "keys", instance: "rack", name: "Keys", track: "a", midi_channel: 4, output: 1 },
    { id: "lead", instance: "rack", name: "Lead", track: "b", midi_channel: 1, output: 16 },
  ];
  const edit = { op: "set_instrument_parts", instance: "rack", parts };
  const preview = client.previewTransaction(7, [edit]);
  await Promise.resolve();
  assert.deepEqual(socket.sent[0], { op: "preview_transaction", revision: 7, edits: [edit] });
  socket.reply('{"ok":true,"result":{"revision":7}}');
  const { revision } = await preview;
  const save = client.setInstrumentParts(revision, "rack", parts);
  await Promise.resolve();
  assert.deepEqual(socket.sent[1], { ...edit, revision });
  socket.reply('{"ok":true,"result":{"revision":8}}');
  assert.equal((await save).revision, 8);
  client.close();
});

test("offline devices use explicit commands and the caller revision", async t => {
  const { client, socket } = await socketFixture(t);
  const page = client.listPluginDevices();
  await Promise.resolve();
  assert.deepEqual(socket.sent, [{ op: "list_plugin_devices" }]);
  socket.reply('{"ok":true,"result":{"revision":42,"devices":[]}}');
  const { revision } = await page;
  const placement = { action: "add", track: "keys", new_instance: "rack",
    format: "vst2", class_id: "f123abcd", fingerprint: "1".repeat(64) };
  const edit = client.editPluginDevice(revision, { ...placement, revision: 1 });
  await Promise.resolve();
  assert.deepEqual(socket.sent[1], { op: "edit_plugin_device", ...placement, revision });
  socket.reply('{"ok":true,"result":{"revision":43,"instance_id":"rack"}}');
  const placed = await edit;
  assert.equal(placed.instance_id, "rack");

  const readback = client.listPluginDevices();
  await Promise.resolve();
  assert.deepEqual(socket.sent[2], { op: "list_plugin_devices" });
  const listing = { revision: placed.revision, devices: [{
    instance_id: placed.instance_id, format: "vst2", class_id: "F123ABCD",
    plugin_id: "vst2_F123ABCD", fingerprint: placement.fingerprint,
    load_authorized: false, gui_authorized: false, bound: false,
  }] };
  socket.reply(JSON.stringify({ ok: true, result: listing }));
  assert.deepEqual(await readback, listing);
  client.close();
});

test("curve transfers preserve units, options and the original revision", async t => {
  const { client, socket } = await socketFixture(t);
  const input = { format: "points", points: [[0, 1], [1, 0]] };
  const transform = { kind: "staircase", points: [{ id: "p", x: 0, y: 1 }] };
  for (const [call, request] of [
    [() => client.previewCurveImport({ input }), { op: "preview_curve_import", input }],
    [() => client.previewCurveTransform(transform), { op: "preview_curve_transform", transform }],
    [() => client.exportCurve({ source: "rise", format: "txt" }),
      { op: "export_curve", source: "rise", format: "txt" }],
    [() => client.importMidiControls(3, "rise.mid", "keys", { channel: 4, beat: 0, revision: 5 }),
      { op: "import_midi_controls", revision: 3, path: "rise.mid", track: "keys", channel: 4, beat: 0 }],
  ]) {
    const reply = call();
    await Promise.resolve();
    assert.deepEqual(socket.sent.at(-1), request);
    socket.reply('{"ok":true,"result":{"revision":3}}');
    assert.equal((await reply).revision, 3);
  }
  await assert.rejects(client.exportCurve({ op: "undo" }), TypeError);
  await assert.rejects(client.previewCurveImport({ input, options: { length: Infinity } }), TypeError);
  assert.equal(socket.sent.length, 4);
  client.close();
});
