// Run only against the isolated, frame-bounded project in tools/media_tests.py.
import assert from "node:assert/strict";
import { argv } from "node:process";
import { connect, type Edit, type VeltoClient } from "./index.mjs";

const clip = "lead:take";

async function checkMap(client: VeltoClient, revision: number, points: [number, number][]) {
  for (const [beat, source_frame] of points) {
    const forward = await client.convertTime({ clip, beat, sample_rate: 44100 });
    assert.equal(forward.revision, revision);
    assert.equal(forward.source_frame, source_frame);
    assert.equal(forward.source_sample_rate, 48000);
    assert.equal(forward.frame, beat * 22050);
    const inverse = await client.convertTime({ clip, source_frame });
    assert.equal(inverse.beat, beat);
    assert.equal(inverse.local_seconds, beat / 2);
  }
  for (const source_frame of [47999, 240001]) {
    await assert.rejects(client.convertTime({ clip, source_frame }), { code: "invalid" });
  }
}

const client = await connect({ port: Number(argv[2]) });
try {
  const { revision, document } = await client.get();
  assert.equal(document.file, argv[3]);
  await checkMap(client, revision, [[0, 48000], [2.5, 96000], [5, 144000], [8.5, 192000], [12, 240000]]);
  const edits: Edit[] = [{
    op: "edit_clip", action: "update", track: "lead", clip, reverse: true,
    warp_edit: { action: "update", id: "midpoint", beat: 4, source_frame: 192000 },
  }];
  const preview = await client.previewTransaction(revision, edits);
  assert.equal((await client.get()).document.source, document.source);
  const saved = await client.transaction(preview.revision, edits);
  assert.equal(saved.revision, revision + 1);
  assert.equal((await client.get()).document.source, preview.source);
  await checkMap(client, saved.revision, [[0, 240000], [2, 216000], [4, 192000], [8, 120000], [12, 48000]]);
} finally {
  client.close();
}
