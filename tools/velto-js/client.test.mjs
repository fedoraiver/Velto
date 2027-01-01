import assert from "node:assert/strict";
import childProcess from "node:child_process";
import { EventEmitter } from "node:events";
import test from "node:test";
import { inspect } from "node:util";
import { connect, createManager } from "./index.mjs";
import { createProject } from "../../examples/javascript/create.mjs";
import { previewSplit, previewTrim, previewWarp } from "../../examples/javascript/media.mjs";

// Control reply timing without opening a port or contacting an existing session.
function mockSockets(t) {
  const original = globalThis.WebSocket;
  t.after(() => { globalThis.WebSocket = original; });
  const sockets = [];
  globalThis.WebSocket = class {
    sent = [];
    constructor(url) {
      sockets.push(this);
      this.url = url;
      queueMicrotask(() => this.onopen());
    }
    send(text) { this.sent.push(JSON.parse(text)); }
    close() { this.closed = true; }
    reply(data) { this.onmessage({ data }); }
  };
  return sockets;
}

async function socketFixture(t, options) {
  const sockets = mockSockets(t);
  const client = await connect(options);
  return { client, socket: sockets[0] };
}

const macOS = process.platform === "darwin";
const endpoint = {
  session_id: "s1", project: macOS ? "/Projects/One.veltopack" : "D:\\Projects\\One.veltopack", port: 51500, pid: 42,
  build: { id: "build", commit: "commit", built_at: "time" }, desktop: false,
};
const second = { ...endpoint, session_id: "s2", project: macOS ? "/Projects/Two.veltopack" : "D:\\Projects\\Two.veltopack", port: 51501, pid: 43 };
const managerPath = macOS ? "/Velto Tools/velto-manager" : "D:\\Velto Tools\\velto-manager.exe";

function mockManager(t) {
  const calls = [];
  const replies = [];
  t.mock.method(childProcess, "execFile", (file, args, options, callback) => {
    assert.equal(file, managerPath);
    assert.deepEqual(args, ["--request"]);
    assert.equal(options.windowsHide, true);
    assert.equal(options.timeout, macOS ? 105000 : 30000);
    assert.ok(!options.shell);
    assert.ok(!Object.keys(options.env).some(key => key.toUpperCase() === "VELTO_MANAGER_TOKEN"));
    const stdin = new EventEmitter();
    stdin.end = input => {
      assert.match(input, /^[^\r\n]+\n$/);
      calls.push(JSON.parse(input));
      const output = replies.shift();
      queueMicrotask(() => callback(null, output));
    };
    return { stdin };
  });
  return { manager: createManager({ managerPath }), calls, replies };
}

test("manager sends only lifecycle messages to stdin and preserves failure codes", async t => {
  const { manager, calls, replies } = mockManager(t);
  const settings = macOS ? "/Velto Tools/shared.json" : "D:\\Velto Tools\\shared.json";
  const first = { project: endpoint.project, desktop: false, settings, create: true };
  const next = { project: second.project, desktop: false, settings, media_dirs: [macOS ? "/Takes " : "D:\\Media"] };
  const previous = process.env.VELTO_MANAGER_TOKEN;
  process.env.VELTO_MANAGER_TOKEN = "test-only";
  t.after(() => {
    if (previous === undefined) delete process.env.VELTO_MANAGER_TOKEN;
    else process.env.VELTO_MANAGER_TOKEN = previous;
  });
  for (const [call, input, result] of [
    [() => manager.openSession(first), { op: "open_session", ...first }, { ...endpoint, reused: false }],
    [() => manager.openSession(next), { op: "open_session", ...next }, second],
    [() => manager.listSessions(), { op: "list_sessions" }, { sessions: [endpoint, second] }],
    [() => manager.showSession("s1"), { op: "show_session", session_id: "s1" }, { ...endpoint, desktop: true }],
    [() => manager.closeSession("s2"), { op: "close_session", session_id: "s2" }, { session_id: "s2", closing: true }],
  ]) {
    replies.push(JSON.stringify({ ok: true, result }) + "\r\n");
    assert.deepEqual(await call(), result);
    assert.deepEqual(calls.shift(), input);
  }
  replies.push('{"ok":false,"code":"busy","error":"Busy session"}');
  await assert.rejects(manager.closeSession("s1"), { code: "busy", message: "Busy session" });
  assert.deepEqual(calls, [{ op: "close_session", session_id: "s1" }]);
  assert.equal(manager.manageSession, undefined);
});

test("manager rejects invalid paths, ambiguous sessions and malformed responses", async t => {
  const { manager, calls, replies } = mockManager(t);
  assert.throws(() => createManager({ managerPath: "velto-manager.exe" }), TypeError);
  for (const other of ["/tmp/velto-manager.exe", macOS ? "D:\\velto-manager.exe" : "/tmp/velto-manager"]) {
    assert.throws(() => createManager({ managerPath: other }), TypeError);
  }
  for (const fields of [{ project: "relative" }, { settings: "relative" }, { desktop: 1 },
    { create: "true" }, { media_dirs: [macOS ? "/Takes " : "D:\\Media", "relative"] }]) {
    await assert.rejects(manager.openSession({ project: endpoint.project, desktop: false, ...fields }), TypeError);
  }
  await assert.rejects(manager.closeSession(" "), TypeError);
  assert.deepEqual(calls, []);
  for (const sessions of [[endpoint, endpoint], [{ ...endpoint, port: 0 }], [{ ...endpoint, build: null }]]) {
    replies.push(JSON.stringify({ ok: true, result: { sessions } }));
    await assert.rejects(manager.listSessions(), { code: "protocol" });
  }
  replies.push('{"ok":true,"result":{}}\n{"ok":true,"result":{}}', JSON.stringify({ ok: true, result: second }));
  await assert.rejects(manager.listSessions(), { code: "protocol" });
  await assert.rejects(manager.showSession("s1"), { code: "protocol" });
});

const secret = "ab".repeat(32);

function participant({ session_id, project }, actor_id) {
  return { session_id, project, actor: "Agent", actor_id, client_id: `client-${actor_id}`,
    role: "viewer", tracks: [], capabilities: [], following: false };
}

async function exchange(socket, pending, request, result) {
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(socket.sent.splice(0), [request]);
  socket.reply(JSON.stringify({ ok: true, result }));
  return pending;
}

async function probe(socket, { session_id, project }) {
  await exchange(socket, undefined, { op: "describe" }, { session_id, project });
}

function checkPrivateCredential(row) {
  assert.equal(row.credential, secret);
  assert.equal(Object.hasOwn({ ...row }, "credential"), false);
  assert.ok(!JSON.stringify(row).includes(secret));
  assert.ok(!inspect(row).includes(secret));
  assert.ok(!inspect(row, { showHidden: true }).includes(secret));
}

async function bind(sockets, session, id) {
  const pending = connect({ ...session, actor: " Agent " });
  const socket = sockets.at(-1);
  await probe(socket, session);
  const row = participant(session, id);
  const client = await exchange(socket, pending, {
    op: "bind_session", session_id: session.session_id, actor: "Agent",
  }, { ...row, credential: secret });
  assert.deepEqual(client.binding, row);
  checkPrivateCredential(client.binding);
  return client;
}

test("only absolute packages can be opened, created, discovered or bound", async t => {
  const { manager, calls, replies } = mockManager(t);
  const sockets = mockSockets(t);
  for (const project of ["One.veltopack", "D:\\Projects\\One.velto", "D:\\Projects\\project.velto",
    endpoint.project + ".workspace\\files\\Nested.veltopack", endpoint.project + "\\"]) {
    for (const create of [false, true]) {
      await assert.rejects(manager.openSession({ project, desktop: false, create }), TypeError);
    }
    await assert.rejects(connect({ ...endpoint, project, actor: "Agent" }), TypeError);
  }
  assert.deepEqual(calls, []);
  assert.deepEqual(sockets, []);
  const legacy = { ...endpoint, project: "D:\\Projects\\One.velto" };
  replies.push(JSON.stringify({ ok: true, result: { sessions: [legacy] } }));
  await assert.rejects(manager.listSessions(), { code: "protocol" });
  const pending = connect({ port: endpoint.port, session_id: endpoint.session_id, actor: "Agent", credential: secret });
  await probe(sockets[0], legacy);
  await assert.rejects(pending, { code: "session_mismatch" });
  assert.deepEqual(sockets[0].sent, []);
});

test("package creation never falls back to opening an existing project", async t => {
  const { manager, calls, replies } = mockManager(t);
  for (const desktop of [false, true]) {
    const options = { project: macOS ? "/Projects/New.VELTOPACK" : "D:\\Projects\\New.VELTOPACK", desktop, create: true };
    const created = { ...endpoint, project: options.project, desktop, reused: false };
    replies.push(JSON.stringify({ ok: true, result: created }),
      JSON.stringify({ ok: true, result: { ...created, reused: true } }),
      JSON.stringify({ ok: false, code: "exists", error: "Package exists" }));
    assert.deepEqual(await manager.openSession(options), created);
    await assert.rejects(manager.openSession(options), { code: "protocol" });
    await assert.rejects(manager.openSession(options), { code: "exists" });
    assert.deepEqual(calls.splice(0), Array(3).fill({ op: "open_session", ...options }));
  }
});

test("the desktop example creates a package without an owner claim or external directory grant", async t => {
  const { calls, replies } = mockManager(t);
  const created = { ...endpoint, desktop: true, reused: false };
  replies.push(JSON.stringify({ ok: true, result: created }));
  assert.deepEqual(await createProject(managerPath, endpoint.project), created);
  assert.deepEqual(calls, [{ op: "open_session", project: endpoint.project, desktop: true, create: true }]);
});

test("headless ownership requires an explicit claim and an exclusive new session", async t => {
  const { manager, calls, replies } = mockManager(t);
  const options = { project: endpoint.project, desktop: false, create: true, claim_owner: true };
  for (const fields of [{ desktop: true }, { create: false }, { create: undefined },
    { claim_owner: "true" }, { project: "D:\\Projects\\One.velto" }]) {
    await assert.rejects(manager.openSession({ ...options, ...fields }), TypeError);
  }
  assert.deepEqual(calls, []);
  const created = { ...endpoint, reused: false, credential: secret };
  for (const fields of [{ reused: true }, { reused: undefined }, { desktop: true },
    { credential: undefined }, { credential: "invalid" }]) {
    replies.push(JSON.stringify({ ok: true, result: { ...created, ...fields } }));
    await assert.rejects(manager.openSession(options), { code: "protocol" });
    assert.deepEqual(calls.shift(), { op: "open_session", ...options });
  }
  replies.push(JSON.stringify({ ok: true, result: created }), JSON.stringify({ ok: true, result: { sessions: [created] } }));
  await assert.rejects(manager.openSession({ ...options, claim_owner: false }), { code: "protocol" });
  await assert.rejects(manager.listSessions(), { code: "protocol" });
});

test("a headless creator binds explicitly and edits with the latest project revision", async t => {
  const { manager, calls, replies } = mockManager(t);
  const sockets = mockSockets(t);
  const options = { project: endpoint.project, desktop: false, create: true, claim_owner: true };
  replies.push(JSON.stringify({ ok: true, result: { ...endpoint, reused: false, credential: secret } }));
  const session = await manager.openSession(options);
  assert.deepEqual(calls, [{ op: "open_session", ...options }]);
  checkPrivateCredential(session);
  const pending = connect({ ...session, actor: "Agent", credential: session.credential });
  const [socket] = sockets;
  await probe(socket, session);
  const owner = { ...participant(session, "creator"), role: "owner", capabilities: ["edit", "structure", "manage"] };
  const client = await exchange(socket, pending,
    { op: "bind_session", session_id: session.session_id, actor: "Agent", credential: secret }, owner);
  assert.equal(client.binding.credential, undefined);
  assert.equal(client.binding.role, "owner");
  const { revision } = await exchange(socket, client.get(), { op: "get" }, { revision: 1 });
  const edits = [{ op: "set_tempo", tempo: 112 }, { op: "edit_track", action: "add", name: "Lead" }];
  await exchange(socket, client.previewTransaction(revision, edits),
    { op: "preview_transaction", revision, edits }, { revision, preview: true });
  const commit = await exchange(socket, client.transaction(revision, edits),
    { op: "transaction", revision, edits }, { revision: 2, preview: false });
  const tracks = await exchange(socket, client.query("tracks"), { op: "query", entity: "tracks" },
    { revision: commit.revision, items: [{ id: "lead" }] });
  const clip = { track: tracks.items[0].id, action: "add", start: 0, length: 4 };
  await exchange(socket, client.editClip(tracks.revision, { ...clip, revision: 0 }),
    { op: "edit_clip", revision: 2, ...clip }, { revision: 3 });
  const clips = await exchange(socket, client.query("clips"), { op: "query", entity: "clips" },
    { revision: 3, items: [{ uid: "lead:first" }] });
  const note = { action: "add", track: clip.track, clip: clips.items[0].uid, start: 0, midi: 60 };
  await exchange(socket, client.editNote(clips.revision, note),
    { op: "edit_note", revision: 3, ...note }, { revision: 4 });
  await assert.rejects(client.executeAction("test"), { code: "forbidden" });
  await assert.rejects(client.transaction(4, [{ ...edits[0], credential: secret }]), TypeError);
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("a reused port never receives credentials and a rejected login never retries as a viewer", async t => {
  const sockets = mockSockets(t);
  const options = { ...endpoint, actor: "Agent", credential: secret };
  for (const info of [second, { ...endpoint, project: second.project }, {}]) {
    const pending = connect(options);
    const socket = sockets.at(-1);
    await probe(socket, info);
    await assert.rejects(pending, { code: "session_mismatch" });
    assert.deepEqual(socket.sent, []);
    assert.equal(socket.closed, true);
  }
  const pending = connect(options);
  const socket = sockets.at(-1);
  await probe(socket, endpoint);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(socket.sent, [{ op: "bind_session", session_id: "s1", actor: "Agent", credential: secret }]);
  socket.reply(JSON.stringify({ ok: false, code: "denied", error: `Invalid credential ${secret}` }));
  await assert.rejects(pending, error => error.code === "denied" && !inspect(error).includes(secret));
  assert.equal(socket.closed, true);
  assert.equal(sockets.length, 4);
});

test("reconnect rejects echoed credentials, revoked roles and malformed live grants", async t => {
  const sockets = mockSockets(t);
  for (const changes of [{ credential: secret }, { role: "revoked" }, { role: "write" },
    { capabilities: ["unknown"] }, { tracks: [null] }, { client_id: "" }, { workspace: "other" }]) {
    const pending = connect({ ...endpoint, actor: "Agent", credential: secret });
    const socket = sockets.at(-1);
    await probe(socket, endpoint);
    const reply = exchange(socket, pending,
      { op: "bind_session", session_id: "s1", actor: "Agent", credential: secret },
      { ...participant(endpoint, "a"), ...changes });
    await assert.rejects(reply, { code: "session_mismatch" });
    assert.equal(socket.closed, true);
  }
  const client = await bind(sockets, endpoint, "b");
  for (const participants of [[{ ...client.binding, credential: secret }], [client.binding, client.binding]]) {
    const reply = exchange(sockets.at(-1), client.listParticipants(), { op: "list_participants" },
      { session_id: "s1", participants });
    await assert.rejects(reply, { code: "protocol" });
  }
  client.close();
});

test("reconnecting preserves the actor and keeps selection local to each client ID", async t => {
  const sockets = mockSockets(t);
  const first = await bind(sockets, endpoint, "a");
  const pending = connect({ ...endpoint, actor: "Renamed", credential: first.binding.credential });
  const socket = sockets[1];
  await probe(socket, endpoint);
  const row = { ...first.binding, actor: "Renamed", client_id: "other", role: "contributor",
    capabilities: ["edit"], tracks: ["lead"] };
  const other = await exchange(socket, pending,
    { op: "bind_session", session_id: "s1", actor: "Renamed", credential: secret }, row);
  assert.equal(first.binding.actor_id, other.binding.actor_id);
  assert.notEqual(first.binding.client_id, other.binding.client_id);
  const client_id = first.binding.client_id;
  await exchange(socket, other.followSelection(true, client_id),
    { op: "follow_selection", follow: true, client_id }, { follow: true, client_id });
  const participants = [{ ...row, client_id }, { ...row, following: true, following_client_id: client_id },
    { ...participant(endpoint, "desktop"), role: "owner", capabilities: ["manage"] }];
  const list = await exchange(socket, other.listParticipants(), { op: "list_participants" },
    { session_id: "s1", participants });
  assert.equal(list.participants.find(p => p.client_id === "other").following_client_id, client_id);
  await exchange(socket, other.followSelection(false), { op: "follow_selection", follow: false }, { follow: false });
  await assert.rejects(other.followSelection(true, " "), TypeError);
  first.close();
  other.close();
});

test("live grants preserve defaults, explicit clears, review decisions and revocation", async t => {
  const sockets = mockSockets(t);
  const client = await bind(sockets, endpoint, "a");
  const [socket] = sockets;
  const actor_id = "peer";
  for (const args of [[" ", "viewer"], [actor_id, "write"], [actor_id, "editor", ["x", "x"]],
    [actor_id, "editor", [], null], [actor_id, "editor", [], ["unknown"]]]) {
    await assert.rejects(client.setParticipant(...args), TypeError);
  }
  assert.deepEqual(socket.sent, []);
  const denied = client.setParticipant(actor_id, "owner");
  await Promise.resolve();
  assert.deepEqual(socket.sent.shift(), { op: "set_participant", actor_id, role: "owner" });
  socket.reply('{"ok":false,"code":"denied","error":"Permission denied"}');
  await assert.rejects(denied, { code: "denied" });
  const current = { ...client.binding, role: "owner", capabilities: ["manage", "review"] };
  await exchange(socket, client.listParticipants(), { op: "list_participants" },
    { session_id: "s1", participants: [current] });
  for (const grant of [{ role: "editor" }, { role: "editor", capabilities: ["edit", "save"] },
    { role: "contributor", tracks: ["lead"], capabilities: ["edit"] },
    { role: "reviewer", capabilities: [] }, { role: "revoked" }]) {
    await exchange(socket, client.setParticipant(actor_id, grant.role, grant.tracks, grant.capabilities),
      { op: "set_participant", actor_id, ...grant }, { actor_id, tracks: [], capabilities: [], ...grant });
  }
  await exchange(socket, client.resolveProposal(4, "p1", false),
    { op: "resolve_proposal", revision: 4, proposal_id: "p1", accept: false },
    { revision: 4, proposal_id: "p1", accepted: false, changed: false });
  const revoked = client.resolveProposal(4, "p2", true);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(socket.sent.shift(), { op: "resolve_proposal", revision: 4, proposal_id: "p2", accept: true });
  socket.reply('{"ok":false,"code":"denied","error":"Access revoked"}');
  await assert.rejects(revoked, { code: "denied" });
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("ordinary connections cannot issue participant commands", async t => {
  const { client, socket } = await socketFixture(t);
  await assert.rejects(client.setParticipant("a", "editor"), { code: "forbidden" });
  await assert.rejects(client.resolveProposal(3, "p", true), { code: "forbidden" });
  await assert.rejects(client.updateDraftProposal(3, "p", 1, "Update"), { code: "forbidden" });
  await assert.rejects(client.withdrawDraftProposal(3, "p", 1), { code: "forbidden" });
  await assert.rejects(client.followSelection(true), { code: "forbidden" });
  await assert.rejects(client.listParticipants(), { code: "forbidden" });
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("each managed socket verifies its endpoint and keeps an independent identity and request queue", async t => {
  const sockets = mockSockets(t);
  const a = await bind(sockets, endpoint, "a");
  const b = await bind(sockets, second, "b");
  const c = await bind(sockets, endpoint, "c");
  assert.deepEqual(sockets.map(s => s.url), [
    "ws://127.0.0.1:51500/v1", "ws://127.0.0.1:51501/v1", "ws://127.0.0.1:51500/v1",
  ]);
  const participants = [{ ...a.binding, role: "contributor", tracks: ["keys"], capabilities: ["edit"] }, c.binding];
  const list = a.listParticipants();
  assert.deepEqual(await exchange(sockets[1], b.followSelection(true),
    { op: "follow_selection", follow: true }, { follow: true }), { follow: true });
  const result = await exchange(sockets[0], list, { op: "list_participants" }, { session_id: "s1", participants });
  assert.deepEqual(result.participants, participants);
  assert.equal(a.binding.role, "viewer");
  assert.throws(() => { a.binding.session_id = "s2"; }, TypeError);
  assert.throws(() => a.binding.capabilities.push("manage"), TypeError);
  await exchange(sockets[1], b.select("keys", "intro"), { op: "select", track: "keys", clip: "intro" }, {});
  const pending = a.get();
  const queued = a.transaction(1, []);
  await Promise.resolve();
  sockets[0].onclose();
  await Promise.all([pending, queued].map(p => assert.rejects(p, { code: "transport" })));
  assert.deepEqual(sockets[0].sent, [{ op: "get" }]);
  assert.equal(sockets.length, 3);
  const replacement = await bind(sockets, endpoint, "d");
  assert.notEqual(replacement.binding.actor_id, a.binding.actor_id);
  await exchange(sockets[2], c.get(), { op: "get" }, { revision: 4 });
  for (const client of [b, c, replacement]) client.close();
});

test("close one participant connection and keep working in the other project", async t => {
  const sockets = mockSockets(t);
  const first = await bind(sockets, endpoint, "a");
  const other = await bind(sockets, second, "b");

  // Leave the first project without asking the manager to shut it down.
  first.close();
  assert.equal(sockets[0].closed, true);
  assert.ok(!sockets[1].closed);
  await assert.rejects(first.get(), { code: "closed" });
  assert.deepEqual(sockets[0].sent, []);

  const snapshot = await exchange(sockets[1], other.get(), { op: "get" }, {
    session_id: second.session_id, build: second.build, revision: 4, cursor: 2,
    status: {}, document: { file: second.project, revision: 4, project: null, source: "", error: null },
  });
  assert.equal(snapshot.session_id, other.binding.session_id);
  assert.equal(snapshot.document.file, second.project);
  assert.equal(sockets.length, 2);
  other.close();
});

test("a failed bind never exposes a client or falls back to the default port", async t => {
  const sockets = mockSockets(t);
  for (const options of [{ actor: "Agent", session_id: "s1" }, { ...endpoint, actor: " " },
    { ...endpoint, actor: "a\nb" }, { ...endpoint, actor: "x".repeat(257) },
    { ...endpoint }, { port: 51500, actor: "Agent" }, { credential: secret }]) {
    await assert.rejects(connect(options));
  }
  for (const credential of ["", null, 42, secret.toUpperCase(), secret.slice(1), secret + "0"]) {
    await assert.rejects(connect({ ...endpoint, actor: "Agent", credential }), TypeError);
  }
  assert.equal(sockets.length, 0);
  for (const changes of [{ role: "owner" }, { following: true }, { tracks: ["keys"] }, { actor_id: " " },
    { client_id: 1 }, { capabilities: ["edit"] }, { credential: undefined }, { credential: "x" },
    { session_id: "s2" }, { project: second.project }, { actor: "Other" }, null]) {
    const pending = connect({ ...endpoint, actor: "Agent", token: "ignored", role: "owner" });
    const socket = sockets.at(-1);
    await probe(socket, endpoint);
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(socket.sent, [{ op: "bind_session", session_id: "s1", actor: "Agent" }]);
    socket.reply(JSON.stringify(changes
      ? { ok: true, result: { ...participant(endpoint, "a"), credential: secret, ...changes } }
      : { ok: false, code: "denied", error: "Binding denied" }));
    await assert.rejects(pending, { code: changes ? "session_mismatch" : "denied" });
    assert.equal(socket.closed, true);
  }
});

test("bound clients cannot start actions, switch sessions or request arbitrary file and device operations", async t => {
  const sockets = mockSockets(t);
  const client = await bind(sockets, endpoint, "a");
  const [socket] = sockets;
  for (const name of ["manageSession", "openSession", "bindSession"]) {
    assert.equal(client[name], undefined);
  }
  for (const request of [
    client.executeAction("velto.set_participant"), client.getContext({ session_id: "s2" }),
    client.realtimeStatus(), client.setRealtimeMode("realtime"), client.setAudioInput({ armed: true }),
    client.packProject(3, { path: "File.veltopack" }), client.collectProject(3, {}),
    client.newFromTemplate(3, "template", "Draft.veltopack"), client.recoverBackup(3, "backup", "Recovered.veltopack"),
    client.relinkMediaLink(3, "Media/a", "D:\\Other"), client.editPluginDevice(3, {}),
  ]) await assert.rejects(request, { code: "forbidden" });
  assert.deepEqual(socket.sent, []);
  const list = client.listParticipants();
  const queued = client.get();
  await Promise.resolve();
  socket.reply('{"ok":true,"result":{"session_id":"s2","participants":[]}}');
  await Promise.all([list, queued].map(p => assert.rejects(p, { code: "session_mismatch" })));
  assert.deepEqual(socket.sent, [{ op: "list_participants" }]);
  assert.equal(socket.closed, true);
});

test("workspace selection is per socket and only the engine supplies defaults and save access", async t => {
  const sockets = mockSockets(t);
  for (const workspace of ["team", "", null, false, { toJSON: () => "shared" }]) {
    await assert.rejects(connect({ ...endpoint, actor: "Agent", workspace }), TypeError);
  }
  await assert.rejects(connect({ port: endpoint.port, workspace: "independent" }), TypeError);
  assert.equal(sockets.length, 0);
  const clients = [];
  for (const workspace of ["shared", "independent"]) {
    const pending = connect({ ...endpoint, actor: "Agent", credential: secret, workspace });
    const socket = sockets.at(-1);
    await probe(socket, endpoint);
    const client = await exchange(socket, pending,
      { op: "bind_session", session_id: "s1", actor: "Agent", credential: secret, workspace },
      { ...participant(endpoint, "same"), client_id: workspace, role: "editor", capabilities: ["edit"], workspace });
    clients.push(client);
    assert.equal(client.binding.workspace, workspace);
    await assert.rejects(client.editTrack(7, { workspace: "shared" }), { code: "forbidden" });
    const status = await exchange(socket, client.draftStatus(), { op: "draft_status" },
      { revision: 7, workspace, can_save: false, behind: true, dirty: true, base_revision: 3, shared_revision: 5 });
    assert.equal(status.workspace, workspace);
    assert.equal(status.can_save, false);
    assert.equal(status.behind, true);
    const preview = await exchange(socket, client.syncWorkspace(status.revision, true),
      { op: "sync_workspace", revision: 7, preview: true }, { revision: 7, changed: true, diff: "+saved" });
    assert.equal(preview.diff, "+saved");
    const merged = await exchange(socket, client.syncWorkspace(preview.revision, false),
      { op: "sync_workspace", revision: 7, preview: false }, { revision: 8, changed: true, diff: preview.diff });
    assert.equal(merged.revision, 8);
    assert.deepEqual(socket.sent, []);
  }
  assert.equal(clients[0].binding.actor_id, clients[1].binding.actor_id);
  for (const client of clients) client.close();
});

test("two bindings for one actor use the draft revision independently of the shared snapshot", async t => {
  const sockets = mockSockets(t);
  const first = await bind(sockets, endpoint, "a");
  const pending = connect({ ...endpoint, actor: "Peer", credential: first.binding.credential, workspace: "independent" });
  const [one, two] = sockets;
  await probe(two, endpoint);
  const peer = await exchange(two, pending,
    { op: "bind_session", session_id: "s1", actor: "Peer", credential: secret, workspace: "independent" },
    { ...first.binding, actor: "Peer", client_id: "peer", role: "editor", capabilities: ["edit", "propose"] });
  const draft = { dirty: true, base_revision: 2, shared_revision: 3 };
  const view = { revision: 7, document: { source: "private" }, draft, package: { dirty: true } };
  const snapshot = await exchange(one, first.get(), { op: "get" }, view);
  assert.equal(snapshot.package.dirty, snapshot.draft.dirty);
  const status = await exchange(two, peer.draftStatus(), { op: "draft_status" }, { revision: 7, ...draft });
  assert.equal(status.revision, snapshot.revision);
  const shared = await exchange(two, peer.sharedSnapshot(), { op: "shared_snapshot" },
    { revision: 3, document: { source: "published" } });
  assert.equal(shared.revision, status.shared_revision);
  assert.notEqual(shared.document.source, snapshot.document.source);
  const update = await exchange(one, first.sync(snapshot.revision), { op: "sync", since: 7 },
    { ...view, document: null, draft: { ...draft, shared_revision: 4 } });
  assert.equal(update.document, null);
  assert.equal(update.draft.shared_revision, 4);
  const kept = await exchange(one, first.keepDraft(update.revision),
    { op: "keep_draft", revision: 7 }, { revision: 7, draft: update.draft });
  first.close();
  assert.deepEqual(one.sent, []);
  const title = "Review the draft";
  const proposal = await exchange(two, peer.submitDraft(kept.revision, title),
    { op: "submit_draft", revision: 7, title }, { revision: 7, proposal_id: "review" });
  assert.equal(proposal.proposal_id, "review");
  const discarded = await exchange(two, peer.discardDraft(proposal.revision),
    { op: "discard_draft", revision: 7 }, { revision: 8, draft: { dirty: false, base_revision: 4, shared_revision: 4 } });
  assert.equal(discarded.draft.dirty, false);
  peer.close();
  assert.deepEqual(two.sent, []);
});

test("draft publication preserves engine denials and never retries or changes actor", async t => {
  const sockets = mockSockets(t);
  const client = await bind(sockets, endpoint, "a");
  const [socket] = sockets;
  await assert.rejects(client.submitDraft(5, " "), TypeError);
  await assert.rejects(client.undoChange(5, { actor: "other" }), { code: "forbidden" });
  await assert.rejects(client.editTrack(5, { actor_id: "other" }), { code: "forbidden" });
  for (const code of ["denied", "conflict"]) {
    const pending = client.savePackage(5);
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(socket.sent.splice(0), [{ op: "save_package", revision: 5 }]);
    socket.reply(JSON.stringify({ ok: false, code, error: "Cannot publish", revision: 6 }));
    await assert.rejects(pending, { code, revision: 6 });
  }
  const view = await exchange(socket, client.sync(), { op: "sync" }, { revision: 6, status: { undo_id: 41 } });
  const undone = await exchange(socket, client.undo(view.revision, view.status.undo_id),
    { op: "undo", revision: 6, transaction_id: 41 }, { revision: 7, status: { redo_id: 41 } });
  const redone = await exchange(socket, client.redo(undone.revision, undone.status.redo_id),
    { op: "redo", revision: 7, transaction_id: 41 }, { revision: 8 });
  const draft = { dirty: false, base_revision: 9, shared_revision: 9 };
  const saved = await exchange(socket, client.savePackage(redone.revision, "Publish reviewed changes"),
    { op: "save_package", revision: 8, message: "Publish reviewed changes" }, { revision: 9, draft });
  assert.deepEqual(saved.draft, draft);
  client.close();
  assert.deepEqual(socket.sent, []);
});

test("draft proposal updates, withdrawals and review target the inspected version", async t => {
  const sockets = mockSockets(t);
  const client = await bind(sockets, endpoint, "a");
  const [socket] = sockets;
  const proposal_id = "draft-one";
  const version = { version: 1, title: "First", diff: "+one", shared_revision: 2 };
  const first = { kind: "draft", revision: 5, proposal_id, ...version, versions: [version] };
  const submitted = await exchange(socket, client.submitDraft(5, "First"),
    { op: "submit_draft", revision: 5, title: "First" }, first);
  const next = { ...version, version: 2, title: "Revised", diff: "+two" };
  const updated = await exchange(socket, client.updateDraftProposal(6, proposal_id, submitted.version, next.title),
    { op: "update_draft_proposal", revision: 6, proposal_id, version: 1, title: next.title },
    { ...first, revision: 6, ...next, versions: [version, next] });
  assert.deepEqual(updated.versions.map(v => v.diff), ["+one", "+two"]);
  const stale = client.resolveProposal(6, proposal_id, true, submitted.version);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(socket.sent.splice(0), [{ op: "resolve_proposal", revision: 6, proposal_id, accept: true, version: 1 }]);
  socket.reply('{"ok":false,"code":"conflict","error":"Proposal changed","revision":6}');
  await assert.rejects(stale, { code: "conflict", revision: 6 });
  const withdrawn = await exchange(socket, client.withdrawDraftProposal(6, proposal_id, updated.version),
    { op: "withdraw_draft_proposal", revision: 6, proposal_id, version: 2 },
    { revision: 6, proposal_id, shared_revision: 2, version: 2, versions: updated.versions, withdrawn: true, changed: false });
  assert.equal(withdrawn.withdrawn, true);
  assert.deepEqual(withdrawn.versions, updated.versions);
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("network edits send a single graph at the specified revision", async t => {
  const { client, socket } = await socketFixture(t);
  const network = { id: "rack", source: "keys", target: null, nodes: [], edges: [], groups: [] };
  await exchange(socket, client.editNetwork(9, network),
    { op: "edit_network", revision: 9, network }, { revision: 10 });
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("workspace history pins another actor's step and reverts only the requested draft changes", async t => {
  const sockets = mockSockets(t);
  const client = await bind(sockets, endpoint, "a");
  const [socket] = sockets;
  const edits = [{ op: "set_track", track: "keys", pan: 0.2 }];
  await exchange(socket, client.transaction(4, edits, "Pan keys"),
    { op: "transaction", revision: 4, edits, name: "Pan keys" }, { revision: 5 });
  const history = await exchange(socket, client.listTransactions(), { op: "list_transactions" },
    { revision: 6, transactions: [{ id: 42, actor_id: "peer", name: "Rename track", applied: true }] });
  const [step] = history.transactions;
  assert.notEqual(step.actor_id, client.binding.actor_id);
  const view = await exchange(socket, client.status(), { op: "status" }, { revision: 6, status: { undo_id: step.id } });
  const undone = await exchange(socket, client.undo(view.revision, view.status.undo_id),
    { op: "undo", revision: 6, transaction_id: 42 }, { revision: 7, status: { redo_id: step.id } });
  const redone = await exchange(socket, client.redo(undone.revision, undone.status.redo_id),
    { op: "redo", revision: 7, transaction_id: 42 }, { revision: 8 });
  const conflicts = [{ id: "line", current: "theirs", original: "ours" }];
  const preview = await exchange(socket, client.revertTransaction(redone.revision, step.id, true),
    { op: "revert_transaction", revision: 8, transaction_id: 42, preview: true },
    { revision: 8, diff: "-theirs", conflicts, changed: true });
  assert.deepEqual(preview.conflicts, conflicts);
  const resolutions = { line: { manual: "combined" } };
  const apply = client.revertTransaction(preview.revision, step.id, false, resolutions);
  resolutions.line.manual = "mutated";
  const reverted = await exchange(socket, apply, {
    op: "revert_transaction", revision: 8, transaction_id: 42, preview: false, resolutions: { line: { manual: "combined" } },
  }, { revision: 9, diff: "+combined", changed: true, conflicts: [] });
  assert.equal(reverted.revision, 9);
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("snapshot history forwards commit IDs, resolutions, explicit tag deletion and restore previews", async t => {
  const sockets = mockSockets(t);
  const client = await bind(sockets, endpoint, "a");
  const [socket] = sockets;
  const id = "a".repeat(40);
  const { commits } = await exchange(socket, client.listCommits(), { op: "list_commits" },
    { commits: [{ id, message: "Initial", author: "Writer", committer: "Owner", tags: ["first"] }] });
  const commit = commits[0].id;
  assert.deepEqual(commits[0].tags, ["first"]);
  const preview = await exchange(socket, client.revertCommit(9, commit, true),
    { op: "revert_commit", revision: 9, commit, preview: true },
    { revision: 9, diff: "-saved", changed: true, conflicts: [
      { id: "a", current: "1", original: "2" }, { id: "b", current: "3", original: "4" },
    ] });
  const resolutions = { a: "current", b: "original" };
  const applied = await exchange(socket, client.revertCommit(preview.revision, commit, false, resolutions),
    { op: "revert_commit", revision: 9, commit, preview: false, resolutions },
    { revision: 10, diff: "-saved", changed: true, conflicts: [] });
  for (const target of [commit, null]) {
    await exchange(socket, client.setSnapshotTag("review", target),
      { op: "set_snapshot_tag", name: "review", commit: target }, { name: "review", commit: target });
  }
  for (const preview of [true, false]) {
    await exchange(socket, client.restoreSnapshot(applied.revision, commit, preview),
      { op: "restore_snapshot", revision: 10, commit, preview },
      { revision: preview ? 10 : 11, diff: "+snapshot", changed: true });
  }
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("workspace guards reject missing or imprecise IDs and ambiguous writes before sending", async t => {
  const sockets = mockSockets(t);
  const client = await bind(sockets, endpoint, "a");
  const [socket] = sockets;
  for (const value of [undefined, null, "3", -1, 1.25, Number.MAX_SAFE_INTEGER + 1]) {
    await assert.rejects(client.undo(7, value), TypeError);
    await assert.rejects(client.redo(7, value), TypeError);
    await assert.rejects(client.revertTransaction(7, value, true), TypeError);
    await assert.rejects(client.updateDraftProposal(7, "p", value, "New"), TypeError);
    await assert.rejects(client.withdrawDraftProposal(7, "p", value), TypeError);
    if (value !== undefined) await assert.rejects(client.resolveProposal(7, "p", true, value), TypeError);
  }
  for (const resolutions of [[], null, { a: "other" }, { a: { manual: false } }, { a: { manual: "", extra: true } }]) {
    await assert.rejects(client.revertCommit(7, "base", false, resolutions), TypeError);
  }
  await assert.rejects(client.syncWorkspace(7), TypeError);
  await assert.rejects(client.revertTransaction(7, 3, "false"), TypeError);
  await assert.rejects(client.revertCommit(7, "", false), TypeError);
  await assert.rejects(client.restoreSnapshot(7, "base"), TypeError);
  await assert.rejects(client.setSnapshotTag("review"), TypeError);
  await assert.rejects(client.setSnapshotTag("review", ""), TypeError);
  await assert.rejects(client.transaction(7, [], { actor: "peer" }), TypeError);
  await assert.rejects(client.savePackage(7, { path: second.project }), TypeError);
  assert.deepEqual(socket.sent, []);
  client.close();
});

test("direct history accepts optional undo and redo guards without a binding", async t => {
  const { client, socket } = await socketFixture(t);
  await exchange(socket, client.undo(3), { op: "undo", revision: 3 }, { revision: 4 });
  await exchange(socket, client.redo(4, 2), { op: "redo", revision: 4, transaction_id: 2 }, { revision: 5 });
  await exchange(socket, client.undo(5, 2), { op: "undo", revision: 5, transaction_id: 2 }, { revision: 6 });
  await exchange(socket, client.redo(6), { op: "redo", revision: 6 }, { revision: 7 });
  client.close();
});

test("managed edits retain the original merge base, proposal and selective undo identifiers", async t => {
  const sockets = mockSockets(t);
  const client = await bind(sockets, endpoint, "a");
  const [socket] = sockets;
  const revision = 5;
  const edits = [{ op: "set_track", track: "keys", gain: -3 }];
  const denied = client.transaction(revision, edits);
  await Promise.resolve();
  assert.deepEqual(socket.sent.shift(), { op: "transaction", revision, edits });
  socket.reply('{"ok":false,"code":"denied","error":"Permission denied","revision":5}');
  await assert.rejects(denied, { code: "denied", revision });
  await assert.rejects(client.proposeTransaction(revision, edits), TypeError);
  await assert.rejects(client.proposeTransaction(revision, edits, "  "), TypeError);
  assert.deepEqual(socket.sent, []);
  const title = "Adjust keys";
  const proposal = await exchange(socket, client.proposeTransaction(revision, edits, title),
    { op: "propose_transaction", revision, edits, title },
    { proposal_id: "p1", actor: "a", stale: false, can_accept: false, can_reject: false });
  assert.equal(proposal.can_reject, false);
  const listed = await exchange(socket, client.listProposals(), { op: "list_proposals" },
    { revision, proposals: [{ ...proposal, stale: true, can_reject: true }] });
  assert.equal(listed.proposals[0].proposal_id, "p1");
  assert.equal(listed.proposals[0].can_accept, false);
  assert.equal(listed.proposals[0].can_reject, true);
  const { base } = await exchange(socket, client.mergeTransaction(revision, edits, { preview: true }),
    { op: "merge_transaction", revision, edits, preview: true }, { revision, base: "reviewed", preview: true });
  const committed = await exchange(socket, client.mergeTransaction(revision, edits, { base }),
    { op: "merge_transaction", revision, edits, base: "reviewed" }, { revision: 7, preview: false });
  const history = await exchange(socket, client.listChanges(), { op: "list_changes" },
    { revision: committed.revision, changes: [
      { transaction_id: "tx0", actor: "a", can_undo: false, objects: ["track:keys"],
        blocked_by: ["tx1"], blocked_reason: "A later edit depends on this track." },
      { transaction_id: "tx1", actor: "a", can_undo: true, objects: ["track:keys"],
        dependencies: ["tx0"], blocked_by: [], blocked_reason: null },
    ] });
  assert.deepEqual(history.changes[0].objects, ["track:keys"]);
  assert.equal(history.changes[0].blocked_reason, "A later edit depends on this track.");
  assert.equal(history.changes[1].blocked_reason, null);
  const { transaction_id, actor } = history.changes[1];
  await exchange(socket, client.undoChange(history.revision, { transaction_id, actor }),
    { op: "undo_change", revision: 7, transaction_id }, { revision: 8, undone: transaction_id });
  await exchange(socket, client.undoChange(8), { op: "undo_change", revision: 8 }, { revision: 9 });
  client.close();
});

test("package copies, templates and recovery keep the current revision and distinct output paths", async t => {
  const { client, socket } = await socketFixture(t);
  const revision = 9;
  const path = "Copy.veltopack";
  await assert.rejects(client.packProject(revision, { path: "Archive" }), TypeError);
  await assert.rejects(client.newFromTemplate(revision, "template", "Draft.velto"), TypeError);
  await assert.rejects(client.recoverBackup(revision, "backup", "Recovered.velto"), TypeError);
  assert.deepEqual(socket.sent, []);
  const plan = { revision, path, project: "D:\\Projects\\Copy.veltopack", created: false, preview_id: "reviewed" };
  const { preview_id } = await exchange(socket, client.packProject(revision, { path }),
    { op: "pack_project", path, revision }, plan);
  const copy = await exchange(socket, client.packProject(revision, { path, preview_id }),
    { op: "pack_project", path, revision, preview_id }, { ...plan, created: true, project_id: "copy" });
  assert.equal(copy.project_id, "copy");
  const template = await exchange(socket, client.newFromTemplate(revision, "template", "Draft.veltopack"),
    { op: "new_from_template", revision, id: "template", path: "Draft.veltopack" },
    { revision, created: true, project: "D:\\Projects\\Draft.veltopack" });
  assert.equal(template.project, "D:\\Projects\\Draft.veltopack");
  const recovered = await exchange(socket, client.recoverBackup(revision, "backup", "Recovered.veltopack"),
    { op: "recover_backup", revision, id: "backup", path: "Recovered.veltopack" },
    { revision, path: "D:\\Projects\\Recovered.veltopack" });
  assert.equal(recovered.path, "D:\\Projects\\Recovered.veltopack");
  client.close();
});

test("direct clients preserve collection modes, confirmations and realtime messages", async t => {
  const { client, socket } = await socketFixture(t);
  assert.equal(client.binding, undefined);
  const revision = 3;
  const mode = "background";
  const path = "Media/a";
  const source = "D:\\Media\\a";
  for (const [call, request] of [
    [() => client.status(), { op: "status" }],
    [() => client.realtimeStatus(), { op: "realtime_status" }],
    [() => client.setRealtimeMode(mode), { op: "set_realtime_mode", mode }],
    [() => client.savePackage(revision), { op: "save_package", revision }],
    [() => client.relinkMediaLink(revision, path, source), { op: "relink_media_link", revision, path, source }],
  ]) {
    assert.deepEqual(await exchange(socket, call(), request, { revision }), { revision });
  }
  for (const [method, op, path] of [
    ["collectProject", "collect_project", "Copy"], ["packProject", "pack_project", "Copy.veltopack"],
  ]) {
    for (const media_mode of ["copy", "symlink"]) {
      const options = { path, media_mode };
      const { preview_id } = await exchange(socket, client[method](revision, { ...options, revision: 1 }),
        { op, revision, ...options }, { preview_id: "preview", media_mode, created: false });
      const result = await exchange(socket, client[method](revision, { ...options, preview_id }),
        { op, revision, ...options, preview_id }, { media_mode, created: true });
      assert.equal(result.media_mode, media_mode);
    }
  }
  client.close();
});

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
  const source = { action: "add", id: "voice", path: "Media/voice.wav", sample_rate: 48000, frames: 576000 };
  const placement = { action: "add", track: "lead", media_id: "voice", offset_frames: 0, duration_frames: 48000 };
  const address = "clip:lead:take:gain_db";
  const calls = [
    client.editMedia(1, { ...source, revision: 99 }),
    client.consolidate(2, { clips: ["lead:take"], start: 1, end: 5, path: "joined.wav", revision: 99 }),
    client.freezeTrack(2, { track: "keys", sample_rate: 44100, revision: 99 }),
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
    { op: "freeze_track", track: "keys", sample_rate: 44100, revision: 2 },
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
    diagnostics: [{ instance: "fx", generation: 11, retry_of: 7, track: "keys",
      class_id: "A".repeat(32), fingerprint: "b".repeat(64), stage: "create",
      reason: "io_changed", flags: 10, message: "Check bus layouts and connections." }],
    error: null, error_kind: null, failed: [{ generation: 7, track: "keys", instances: ["fx"],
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

test("source assistance preserves full Unicode drafts and byte positions", async t => {
  const { client, socket } = await socketFixture(t);
  const source = "title \"曲\"";
  const request = { method: "hover", source, version: 7, offset: Buffer.byteLength(source) };
  const result = client.sourceLanguage(request);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(socket.sent, [{ op: "source_language", ...request }]);
  socket.reply('{"ok":true,"result":{"version":7,"hover":null}}');
  assert.deepEqual(await result, { version: 7, hover: null });
  await assert.rejects(client.sourceLanguage({ ...request, op: "apply" }), TypeError);
  assert.equal(socket.sent.length, 1);
  client.close();
});
