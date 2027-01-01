import childProcess from "node:child_process";
import { macOS, paths, absolute, decodeReply, hideCredential, nonempty, packagePath, validCredential, validPort, VeltoError } from "./wire.mjs";

function session(row, expectedId, claimOwner = false) {
  if (!nonempty(row?.session_id) || (expectedId !== undefined && row.session_id !== expectedId)
      || !packagePath(row.project) || !validPort(row.port) || !Number.isInteger(row.pid)
      || row.pid <= 0 || row.pid > 0xffffffff || typeof row.desktop !== "boolean"
      || !nonempty(row.build?.id) || typeof row.build.commit !== "string"
      || typeof row.build.built_at !== "string") {
    throw new VeltoError("protocol", "Invalid managed session");
  }
  if (claimOwner) {
    if (row.desktop || !validCredential(row.credential)) {
      throw new VeltoError("protocol", "Invalid new owner session");
    }
    hideCredential(row);
  } else if (Object.hasOwn(row, "credential")) {
    throw new VeltoError("protocol", "Unexpected session credential");
  }
  return row;
}

/** Use the selected installation's engine. Never search PATH or run a shell. */
export function createManager({ managerPath }) {
  const executable = macOS ? "velto-manager" : "velto-manager.exe";
  if (!absolute(managerPath) || (macOS ? paths.basename(managerPath)
      : paths.basename(managerPath).toLowerCase()) !== executable) {
    throw new TypeError(`Expected an absolute path to ${executable}`);
  }

  async function request(command) {
    const input = JSON.stringify(command) + "\n";
    const env = { ...process.env };
    for (const key of Object.keys(env)) {
      if (key.toUpperCase() === "VELTO_MANAGER_TOKEN") delete env[key];
    }
    const output = await new Promise((resolve, reject) => {
      // execFile errors can contain the child process's output.
      const fail = error => reject(new VeltoError(error.killed ? "timeout" : "transport",
        command.claim_owner ? "Owner session request failed" : error.message));
      const child = childProcess.execFile(managerPath, ["--request"], {
        env, windowsHide: true, timeout: macOS ? 105000 : 30000, maxBuffer: 512 * 1024, encoding: "utf8",
      }, (error, stdout) => error ? fail(error) : resolve(stdout));
      child.stdin.on("error", fail);
      child.stdin.end(input);
    });
    const reply = decodeReply(output, command.claim_owner);
    if (!reply.ok) throw new VeltoError(reply.code, reply.error, reply.revision);
    if (!command.claim_owner && Object.hasOwn(reply.result ?? {}, "credential")) {
      throw new VeltoError("protocol", "Unexpected manager credential");
    }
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
    async openSession({ project, desktop, create, claim_owner, settings, media_dirs }) {
      if (!packagePath(project)) throw new TypeError("Expected an absolute .veltopack project path");
      if (typeof desktop !== "boolean"
          || (create !== undefined && typeof create !== "boolean")
          || (settings !== undefined && !absolute(settings))
          || (media_dirs !== undefined && (!Array.isArray(media_dirs) || !media_dirs.every(absolute)))) {
        throw new TypeError("Expected absolute paths and boolean desktop and optional create flags");
      }
      if (claim_owner !== undefined && (typeof claim_owner !== "boolean"
          || (claim_owner && (!create || desktop)))) {
        throw new TypeError("Claim ownership only when creating a new headless .veltopack project");
      }
      const row = await request({ op: "open_session", project, desktop, create, claim_owner, settings, media_dirs });
      if (create && row?.reused !== false) {
        throw new VeltoError("protocol", "Expected an exclusively created package");
      }
      return session(row, undefined, claim_owner);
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
