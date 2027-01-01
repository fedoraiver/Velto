import { posix, win32 } from "node:path";

export const macOS = process.platform === "darwin";
export const paths = macOS ? posix : win32;

export class VeltoError extends Error {
  constructor(code, message, revision) {
    super(message);
    this.name = "VeltoError";
    this.code = code;
    this.revision = revision;
  }
}

export function decodeReply(data, privateReply = false) {
  let reply;
  try {
    reply = JSON.parse(data);
  } catch {
    throw new VeltoError("protocol", "Expected a JSON text reply");
  }
  if (reply?.ok === true && Object.hasOwn(reply, "result")) return reply;
  if (reply?.ok === false && typeof reply.code === "string" && typeof reply.error === "string") {
    if (privateReply) {
      // A rejected bind or claim must never echo a private credential in diagnostics.
      reply.error = reply.error.replace(/[a-f0-9]{64}/g, "[redacted]");
      if (/[a-f0-9]{64}/.test(reply.code) || (reply.revision != null && !Number.isSafeInteger(reply.revision))) {
        throw new VeltoError("protocol", "Invalid engine error");
      }
    }
    return reply;
  }
  throw new VeltoError("protocol", "Invalid engine reply");
}

export function validPort(port) {
  return Number.isInteger(port) && port >= 1 && port <= 65535;
}

export function nonempty(value) {
  return typeof value === "string" && value.trim().length > 0;
}

export function absolute(path) {
  return nonempty(path) && !path.includes("\0") && paths.isAbsolute(path)
    && (macOS || paths.parse(path).root.length > 1);
}

export function packageTarget(path) {
  return nonempty(path) && paths.extname(path).toLowerCase() === ".veltopack"
    && !/[\\/]$/.test(path) && !/\.veltopack\.workspace[\\/]/i.test(path);
}

export function packagePath(path) {
  return absolute(path) && packageTarget(path);
}

export function validCredential(value) {
  return typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
}

// Keep newly issued secrets out of JSON, object spreads and default Node inspection.
export function hideCredential(row) {
  const credential = row.credential;
  Object.defineProperty(row, "credential", { get: () => credential, enumerable: false, configurable: false });
}
