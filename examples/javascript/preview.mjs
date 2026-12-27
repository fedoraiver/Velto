import { pathToFileURL } from "node:url";
import { connect } from "../../tools/velto-js/index.mjs";

/**
 * @param {import("../../tools/velto-js/index.mjs").VeltoClient} client
 * @param {number} velocity
 */
export async function previewNote(client, velocity) {
  if (!Number.isInteger(velocity) || velocity < 1 || velocity > 127) {
    throw new RangeError("Expected a velocity from 1 to 127");
  }
  const page = await client.query("notes", {
    fields: ["id", "track", "clip_uid", "velocity"],
    limit: 1,
  });
  const note = page.items[0];
  if (!note) throw new Error("The project has no notes");

  // Address this occurrence in its placement. Keep the revision that supplied both IDs.
  /** @type {import("../../tools/velto-js/index.mjs").Edit[]} */
  const edits = [{
    op: "edit_note", action: "update", scope: "instance",
    track: note.track, clip: note.clip_uid, note_id: note.id, velocity,
  }];
  const preview = await client.previewTransaction(page.revision, edits);
  return { note, edits, preview };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const client = await connect({ port: Number(process.argv[2]) });
  try {
    const velocity = Number(process.argv[3] ?? 96);
    const { note, preview } = await previewNote(client, velocity);
    console.log(JSON.stringify({ note, velocity, revision: preview.revision, changed: preview.changed }));
  } finally {
    client.close();
  }
}
