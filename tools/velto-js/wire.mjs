export class VeltoError extends Error {
  constructor(code, message, revision) {
    super(message);
    this.name = "VeltoError";
    this.code = code;
    this.revision = revision;
  }
}

export function decodeReply(data) {
  let reply;
  try {
    reply = JSON.parse(data);
  } catch {
    throw new VeltoError("protocol", "Expected a JSON text reply");
  }
  if (reply?.ok === true && Object.hasOwn(reply, "result")) return reply;
  if (reply?.ok === false && typeof reply.code === "string" && typeof reply.error === "string") {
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
