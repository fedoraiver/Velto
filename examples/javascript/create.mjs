import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { createManager } from "../../tools/velto-js/index.mjs";

/** Create a new desktop package. An existing destination is an error. */
export function createProject(enginePath, project) {
  return createManager({ enginePath }).openSession({ project, desktop: true, create: true });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [, , enginePath, project] = process.argv;
  if (!enginePath || !project) throw new Error("Usage: node create.mjs ENGINE_PATH NEW_PROJECT.veltopack");
  const session = await createProject(resolve(enginePath), resolve(project));
  console.log(JSON.stringify({ project: session.project, session_id: session.session_id }));
}
