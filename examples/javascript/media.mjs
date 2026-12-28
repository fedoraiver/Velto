import { pathToFileURL } from "node:url";
import { connect, VeltoError } from "../../tools/velto-js/index.mjs";

/** @typedef {import("../../tools/velto-js/index.mjs").VeltoClient} VeltoClient */
/** @typedef {import("../../tools/velto-js/index.mjs").Edit} Edit */

/** @param {VeltoClient} client @param {string[]} fields */
async function requireClipFields(client, fields) {
  const { tools } = await client.describe();
  const properties = tools.find(tool => tool.name === "edit_clip")?.inputSchema.properties;
  for (const field of fields) {
    if (!properties?.[field]) throw new Error(`The engine does not support edit_clip.${field}`);
  }
}

/**
 * Intersect selected media placements with a project beat range. Ignore MIDI.
 * @param {VeltoClient} client
 * @param {import("../../tools/velto-js/index.mjs").Selection} selection
 * @param {number} [fadeSeconds]
 */
export async function previewTrim(client, selection, fadeSeconds) {
  if (fadeSeconds !== undefined) {
    await requireClipFields(client, ["fade_in_seconds", "fade_out_seconds"]);
  }
  const context = await client.getContext({ selection, fields: ["selection"] });
  const { range, clip_uids } = context.selection;
  if (!range || !clip_uids.length) throw new Error("Select clips and a beat range");
  /** @type {Edit[]} */
  const edits = [];
  for (let offset = 0; offset < clip_uids.length; offset += 500) {
    const page = await client.query("clips", { filter: { clip_uids }, offset, limit: 500 });
    if (page.revision !== context.revision) {
      throw new VeltoError("conflict", "Refresh the selection", page.revision);
    }
    for (const clip of page.items) {
      if (!clip.media) continue;
      const target = { track: clip.track, clip: clip.uid };
      const start = Math.max(clip.start, range.start);
      const end = Math.min(clip.start + clip.length, range.end);
      edits.push({ op: "edit_clip", action: "trim", ...target, start, end });
      if (fadeSeconds !== undefined) {
        edits.push({ op: "edit_clip", action: "update", ...target,
          fade_in_seconds: fadeSeconds, fade_out_seconds: fadeSeconds });
      }
    }
  }
  if (!edits.length) throw new Error("The selection has no media clips");
  const preview = await client.previewTransaction(context.revision, edits);
  return { edits, preview };
}

/**
 * Split at a project beat. The left side keeps its UID. Set gain on its copy only.
 * @param {VeltoClient} client
 * @param {string} uid
 * @param {number} at
 * @param {number} copyStart
 * @param {number} [gainDb]
 */
export async function previewSplit(client, uid, at, copyStart, gainDb) {
  if (gainDb !== undefined) await requireClipFields(client, ["gain_db"]);
  const { revision, items: [clip] } = await client.query("clips", { filter: { uid } });
  if (!clip?.media || clip.uid !== uid) throw new Error("Expected a media clip UID");
  const target = { track: clip.track, clip: clip.uid };
  /** @type {Edit[]} */
  const edits = [
    { op: "edit_clip", action: "split", ...target, at },
    { op: "edit_clip", action: "duplicate", ...target, start: copyStart,
      ...(gainDb === undefined ? {} : { gain_db: gainDb }) },
  ];
  const preview = await client.previewTransaction(revision, edits);
  return { edits, preview };
}

/**
 * Preview a longer take, shift pitch and align a source landmark to a project beat.
 * @param {VeltoClient} client
 * @param {string} uid
 * @param {number} beat
 */
export async function previewWarp(client, uid, beat) {
  await requireClipFields(client, ["pitch_semitones", "stretch_ratio", "warp_edit"]);
  const { revision, items: [clip] } = await client.query("clips", { filter: { uid } });
  if (!clip?.media || clip.uid !== uid) throw new Error("Expected a media clip UID");
  const target = { track: clip.track, clip: clip.uid };
  const id = "midpoint";
  const exists = clip.media.warp?.some(point => point.id === id);
  const source_seconds = clip.media.duration_seconds / 2;
  /** @type {Edit[]} */
  const edits = [
    { op: "edit_clip", action: "update", ...target, stretch_ratio: 1.5, pitch_semitones: -3 },
    { op: "edit_clip", action: "update", ...target,
      warp_edit: exists ? { action: "update", id, beat, source_seconds } : { action: "add", id, beat, source_seconds } },
  ];
  const preview = await client.previewTransaction(revision, edits);
  return { edits, preview };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [, , port, mode] = process.argv;
  if (!["trim", "trim-fade", "split", "split-gain", "warp"].includes(mode)) {
    throw new Error("Usage: node media.mjs PORT trim|trim-fade|split|split-gain|warp");
  }
  const client = await connect({ port: Number(port) });
  try {
    const selection = { tracks: ["lead", "double"], range: { start: 1, end: 7 } };
    const { edits, preview } = mode === "warp"
      ? await previewWarp(client, "lead:take", 5)
      : mode.startsWith("trim")
      ? await previewTrim(client, selection, mode === "trim-fade" ? 0.05 : undefined)
      : await previewSplit(client, "lead:take", 4, 12, mode === "split-gain" ? -6 : undefined);
    const clips = preview.project.tracks.flatMap(track => track.clips.filter(c => c.media));
    console.log(JSON.stringify({ revision: preview.revision, edits, clips }));
  } finally {
    client.close();
  }
}
