import assert from "node:assert/strict";
import test from "node:test";
import { connect } from "./index.mjs";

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
  await assert.rejects(client.executeAction("velto.undo", { revision: NaN }), TypeError);
  await assert.rejects(client.waitForAction(undefined), RangeError);
  assert.deepEqual(socket.sent, []);
  client.close();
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

test("offline devices use explicit commands and the caller revision", async t => {
  const { client, socket } = await socketFixture(t);
  const page = client.listPluginDevices();
  await Promise.resolve();
  assert.deepEqual(socket.sent, [{ op: "list_plugin_devices" }]);
  socket.reply('{"ok":true,"result":{"revision":42,"devices":[]}}');
  const { revision } = await page;
  const edit = client.editPluginDevice(revision, { action: "copy", instance: "fx", revision: 1 });
  await Promise.resolve();
  assert.deepEqual(socket.sent[1], { op: "edit_plugin_device", action: "copy", instance: "fx", revision });
  socket.reply('{"ok":true,"result":{"revision":43,"instance_id":"copy"}}');
  assert.equal((await edit).instance_id, "copy");
  client.close();
});
