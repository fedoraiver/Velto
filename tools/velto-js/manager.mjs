import childProcess from "node:child_process";
import { win32 } from "node:path";
import { decodeReply, nonempty, validPort, VeltoError } from "./wire.mjs";

function absolute(path) {
  return nonempty(path) && win32.isAbsolute(path) && win32.parse(path).root.length > 1;
}

function session(row, expectedId) {
  if (!nonempty(row?.session_id) || (expectedId !== undefined && row.session_id !== expectedId)
      || !absolute(row.project) || !validPort(row.port) || !Number.isInteger(row.pid)
      || row.pid <= 0 || row.pid > 0xffffffff || typeof row.desktop !== "boolean"
      || !nonempty(row.build?.id) || typeof row.build.commit !== "string"
      || typeof row.build.built_at !== "string") {
    throw new VeltoError("protocol", "Invalid managed session");
  }
  return row;
}

/** Use the selected installation's engine. Never search PATH or run a shell. */
export function createManager({ enginePath }) {
  if (!absolute(enginePath) || win32.basename(enginePath).toLowerCase() !== "velto-engine.exe") {
    throw new TypeError("Expected an absolute path to velto-engine.exe");
  }

  async function request(command) {
    const input = JSON.stringify(command) + "\n";
    const env = { ...process.env };
    for (const key of Object.keys(env)) {
      if (key.toUpperCase() === "VELTO_MANAGER_TOKEN") delete env[key];
    }
    const output = await new Promise((resolve, reject) => {
      const fail = error => reject(new VeltoError(error.killed ? "timeout" : "transport", error.message));
      const child = childProcess.execFile(enginePath, ["--manage"], {
        env, windowsHide: true, timeout: 30000, maxBuffer: 512 * 1024, encoding: "utf8",
      }, (error, stdout) => error ? fail(error) : resolve(stdout));
      child.stdin.on("error", fail);
      child.stdin.end(input);
    });
    const reply = decodeReply(output);
    if (!reply.ok) throw new VeltoError(reply.code, reply.error, reply.revision);
    return reply.result;
  }

  return {
    async listSessions() {
      const result = await request({ op: "list_sessions" });
      if (!Array.isArray(result?.sessions)) throw new VeltoError("protocol", "Invalid session list");
      const ids = new Set();
      for (const row of result.sessions) {
        const { session_id } = session(row);
        if (ids.has(session_id)) throw new VeltoError("protocol", "Duplicate session ID");
        ids.add(session_id);
      }
      return result;
    },
    async openSession({ project, desktop, create, settings, media_dirs }) {
      if (!absolute(project) || typeof desktop !== "boolean"
          || (create !== undefined && typeof create !== "boolean")
          || (settings !== undefined && !absolute(settings))
          || (media_dirs !== undefined && (!Array.isArray(media_dirs) || !media_dirs.every(absolute)))) {
        throw new TypeError("Expected absolute paths and boolean desktop and optional create flags");
      }
      return session(await request({ op: "open_session", project, desktop, create, settings, media_dirs }));
    },
    async showSession(session_id) {
      if (!nonempty(session_id)) throw new TypeError("Expected a session ID");
      return session(await request({ op: "show_session", session_id }), session_id);
    },
    async closeSession(session_id) {
      if (!nonempty(session_id)) throw new TypeError("Expected a session ID");
      const result = await request({ op: "close_session", session_id });
      if (result?.session_id !== session_id || result.closing !== true) {
        throw new VeltoError("protocol", "Invalid close_session reply");
      }
      return result;
    },
  };
}
