import { setTimeout as delay } from "node:timers/promises";
import {
  decodeReply, hideCredential, nonempty, packagePath, packageTarget, validCredential, validPort, VeltoError,
} from "./wire.mjs";

export { VeltoError };
export { createManager } from "./manager.mjs";

// The engine checks the current grant, track scope and nested edits on each request.
const participantOperations = new Set([
  "describe", "status", "get", "source_language", "sync", "get_context", "list_capabilities", "query", "get_parameter",
  "draft_status", "shared_snapshot", "keep_draft", "discard_draft", "submit_draft", "save_package",
  "sync_workspace", "update_draft_proposal", "withdraw_draft_proposal",
  "list_transactions", "list_commits", "revert_transaction", "revert_commit", "set_snapshot_tag", "restore_snapshot",
  "convert_time", "select", "list_participants", "follow_selection", "set_participant",
  "set_tempo", "edit_track", "edit_clip", "edit_note", "edit_time_map", "resolve_proposal",
  "set_parameter", "preview_transaction", "transaction", "merge_transaction",
  "propose_transaction", "list_proposals", "list_changes", "undo_change", "undo", "redo",
]);

const roles = new Set(["owner", "editor", "contributor", "reviewer", "viewer", "revoked"]);
const capabilities = new Set([
  "edit", "structure", "propose", "review", "manage", "files", "plugins", "devices", "transport", "undo", "save",
]);
const workspaces = new Set(["shared", "independent"]);

function requireId(value, field) {
  if (!Number.isSafeInteger(value) || value < 0) {
    throw new TypeError(`Expected a nonnegative safe integer for ${field}`);
  }
}

function requirePreview(preview) {
  if (typeof preview !== "boolean") throw new TypeError("Specify a boolean preview flag");
}

function requireProposal(proposal_id, version) {
  if (!nonempty(proposal_id)) throw new TypeError("Expected a proposal ID");
  requireId(version, "version");
}

function checkedResolutions(resolutions) {
  if (resolutions === undefined) return;
  if (!resolutions || typeof resolutions !== "object" || Array.isArray(resolutions)
      || ![null, Object.prototype].includes(Object.getPrototypeOf(resolutions))) {
    throw new TypeError("Expected resolutions keyed by conflict ID");
  }
  const result = Object.create(null);
  for (const [id, choice] of Object.entries(resolutions)) {
    if (choice === "current" || choice === "original") {
      result[id] = choice;
    } else if (choice && typeof choice === "object" && !Array.isArray(choice)
        && Object.keys(choice).length === 1 && Object.hasOwn(choice, "manual") && typeof choice.manual === "string") {
      result[id] = { manual: choice.manual };
    } else {
      throw new TypeError("Expected current, original or an object with manual text");
    }
  }
  return result;
}

function validList(items, valid) {
  if (!Array.isArray(items)) return false;
  const seen = new Set();
  for (const item of items) {
    if (!valid(item) || seen.has(item)) return false;
    seen.add(item);
  }
  return true;
}

function validGrant(row) {
  return nonempty(row?.actor_id) && roles.has(row.role) && validList(row.tracks, nonempty)
    && validList(row.capabilities, name => capabilities.has(name));
}

function validParticipant(row) {
  return validGrant(row) && nonempty(row.actor) && nonempty(row.client_id)
    && (row.workspace === undefined || workspaces.has(row.workspace))
    && typeof row.following === "boolean"
    && (row.following_client_id == null || (row.following && nonempty(row.following_client_id)));
}

/** Pass { ...session, actor } for a new viewer. Supply credential explicitly to reconnect. */
export async function connect(options = {}) {
  const { session_id, actor, project, credential, workspace, timeoutMs = 8000 } = options;
  const managed = "session_id" in options || "actor" in options || "project" in options
    || "credential" in options || "workspace" in options;
  const { port = managed ? undefined : 47351 } = options;
  if (!validPort(port)) {
    throw new RangeError("Expected a port from 1 to 65535");
  }
  if (!Number.isInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 2147483647) {
    throw new RangeError("Expected a positive 32-bit timeout in milliseconds");
  }
  if (managed && (!nonempty(session_id) || !nonempty(actor) || /\p{Cc}/u.test(actor.trim())
      || Buffer.byteLength(actor.trim()) > 256 || (project !== undefined && !packagePath(project)))) {
    throw new TypeError("Expected a session ID, actor display name and optional absolute .veltopack path");
  }
  if (credential !== undefined && !validCredential(credential)) {
    throw new TypeError("Expected a 64-character lowercase hexadecimal credential");
  }
  if (workspace !== undefined && !workspaces.has(workspace)) {
    throw new TypeError("Expected workspace shared or independent");
  }
  const socket = new WebSocket(`ws://127.0.0.1:${port}/v1`);
  return Client.open(socket, timeoutMs, managed ? { session_id, actor: actor.trim(), project, credential, workspace } : undefined);
}

class Client {
  #socket;
  #timeoutMs;
  #pending;
  #failure;
  #binding;
  #tail = Promise.resolve();

  static async open(socket, timeoutMs, binding) {
    const client = new Client();
    client.#socket = socket;
    client.#timeoutMs = timeoutMs;
    socket.onopen = () => client.#pending?.resolve();
    socket.onmessage = ({ data }) => client.#receive(data);
    socket.onerror = () => client.#stop("transport", `WebSocket error at ${socket.url}`);
    socket.onclose = () => client.#stop("transport", "Engine disconnected");
    await client.#exchange();
    if (binding) {
      const { session_id, actor, project, credential, workspace } = binding;
      try {
        // A manager port may have been reused. Probe this socket before sending any secret.
        const info = await client.describe();
        if (info?.session_id !== session_id || !packagePath(info.project)
            || (project !== undefined && info.project !== project) || Object.hasOwn(info, "credential")) {
          throw new VeltoError("session_mismatch", "Unexpected session or project");
        }
        const row = await client.#request("bind_session", { session_id, actor, credential, workspace });
        const fresh = credential === undefined;
        if (!validParticipant(row) || row.session_id !== session_id || row.actor !== actor
            || row.project !== info.project || row.following || row.role === "revoked"
            || (fresh ? (row.role !== "viewer" || row.tracks.length || row.capabilities.length
              || !validCredential(row.credential)) : Object.hasOwn(row, "credential"))) {
          throw new VeltoError("session_mismatch", "Unexpected session, project or participant");
        }
        if (fresh) hideCredential(row);
        Object.freeze(row.tracks);
        Object.freeze(row.capabilities);
        client.#binding = Object.freeze(row);
      } catch (error) {
        client.close();
        throw error;
      }
    }
    return client;
  }

  get binding() {
    return this.#binding;
  }

  #stop(code, message) {
    if (this.#failure) return;
    this.#failure = new VeltoError(code, message);
    this.#pending?.reject(this.#failure);
    this.#socket.close();
  }

  close() {
    this.#stop("closed", "Client closed");
  }

  #receive(data) {
    if (!this.#pending) return this.#stop("protocol", "Unexpected engine message");
    let reply;
    try {
      reply = decodeReply(data, this.#pending.privateReply);
    } catch (error) {
      return this.#stop("protocol", error.message);
    }
    if (this.#binding && (reply.code === "session_mismatch" || reply.code === "stale_session"
        || (reply.result?.session_id !== undefined && reply.result.session_id !== this.#binding.session_id))) {
      return this.#stop("session_mismatch", "The engine no longer matches this session");
    }
    if (this.#binding && Object.hasOwn(reply.result ?? {}, "credential")) {
      return this.#stop("protocol", "Unexpected participant credential");
    }
    if (reply.ok) {
      this.#pending.resolve(reply.result);
    } else {
      this.#pending.reject(new VeltoError(reply.code, reply.error, reply.revision));
    }
  }

  async #exchange(body, privateReply = false) {
    if (this.#failure) throw this.#failure;
    this.#pending = Promise.withResolvers();
    this.#pending.privateReply = privateReply;
    const timer = setTimeout(() => this.#stop("timeout", "Engine timed out"), this.#timeoutMs);
    try {
      if (body !== undefined) {
        try {
          this.#socket.send(body);
        } catch (error) {
          this.#stop("transport", privateReply ? "Failed to send binding request" : error.message);
        }
      }
      return await this.#pending.promise;
    } finally {
      clearTimeout(timer);
      this.#pending = undefined;
    }
  }

  async #request(op, args = {}) {
    if (!args || typeof args !== "object" || Array.isArray(args) || "op" in args || "toJSON" in args) {
      throw new TypeError("Expected an options object without op or toJSON");
    }
    if (this.#binding && (!participantOperations.has(op) || "session_id" in args || "actor" in args || "workspace" in args
        || ("actor_id" in args && op !== "set_participant") || ("client_id" in args && op !== "follow_selection"))) {
      throw new VeltoError("forbidden", "Unavailable on a bound participant connection");
    }
    if ((op === "pack_project" || op === "new_from_template" || op === "recover_backup")
        && !packageTarget(args.path)) {
      throw new TypeError("Expected a new .veltopack destination");
    }
    if (!this.#binding && (op === "set_participant" || op === "resolve_proposal" || op === "follow_selection"
        || op === "list_participants" || op === "update_draft_proposal" || op === "withdraw_draft_proposal")) {
      throw new VeltoError("forbidden", "A managed participant connection is required");
    }
    // Capture the arguments now. Replies have no request IDs, so send one at a time.
    const body = JSON.stringify({ op, ...args }, (key, value) => {
      if (this.#binding && key === "credential") {
        throw new TypeError("Credentials are only accepted when binding a session");
      }
      // JSON would silently turn NaN and infinities into null, dropping optional guards.
      if (typeof value === "number" && !Number.isFinite(value)) {
        throw new TypeError(`Expected a finite number for ${key}`);
      }
      return value;
    });
    const result = this.#tail.then(() => this.#exchange(body, op === "bind_session"));
    // An engine rejection leaves the socket usable. A lost reply invalidates the queue.
    this.#tail = result.catch(() => {});
    return result;
  }

  sourceLanguage(request) {
    return this.#request("source_language", request);
  }

  get() {
    return this.#request("get");
  }

  sync(since) {
    return this.#request("sync", { since });
  }

  draftStatus() {
    return this.#request("draft_status");
  }

  async syncWorkspace(revision, preview) {
    requirePreview(preview);
    return this.#request("sync_workspace", { revision, preview });
  }

  sharedSnapshot() {
    return this.#request("shared_snapshot");
  }

  describe() {
    return this.#request("describe");
  }

  status() {
    return this.#request("status");
  }

  async listParticipants() {
    const result = await this.#request("list_participants");
    const rows = result?.participants;
    if (result?.session_id !== this.#binding.session_id || !Array.isArray(rows)
        || !rows.every(row => validParticipant(row) && !Object.hasOwn(row, "credential"))
        || new Set(rows.map(row => row.client_id)).size !== rows.length) {
      throw new VeltoError("protocol", "Invalid participant list");
    }
    return result;
  }

  async setParticipant(actor_id, role, tracks, overrides) {
    if (!nonempty(actor_id) || !roles.has(role) || (tracks !== undefined && !validList(tracks, nonempty))
        || (overrides !== undefined && !validList(overrides, name => capabilities.has(name)))) {
      throw new TypeError("Expected an actor ID, role and optional unique tracks and capabilities");
    }
    const row = await this.#request("set_participant", {
      actor_id, role, tracks: tracks && [...tracks], capabilities: overrides && [...overrides],
    });
    if (!validGrant(row) || row.actor_id !== actor_id || row.role !== role) {
      throw new VeltoError("protocol", "Invalid participant grant");
    }
    return row;
  }

  async followSelection(follow, client_id) {
    if (typeof follow !== "boolean" || (client_id !== undefined && !nonempty(client_id))) {
      throw new TypeError("Expected a follow flag and optional client ID");
    }
    return this.#request("follow_selection", { follow, client_id });
  }

  select(track, clip) {
    return this.#request("select", { track, clip });
  }

  realtimeStatus() {
    return this.#request("realtime_status");
  }

  setRealtimeMode(mode) {
    return this.#request("set_realtime_mode", { mode });
  }

  listPlugins() {
    return this.#request("list_plugins");
  }

  listPluginDevices() {
    return this.#request("list_plugin_devices");
  }

  setInstrumentParts(revision, instance, parts) {
    return this.#request("set_instrument_parts", { revision, instance, parts });
  }

  listPluginHosts() {
    return this.#request("list_plugin_hosts");
  }

  editNetwork(revision, network) {
    return this.#request("edit_network", { revision, network });
  }
  editPluginDevice(revision, edit) {
    return this.#request("edit_plugin_device", { ...edit, revision });
  }

  listCapabilities() {
    return this.#request("list_capabilities");
  }

  getKeymaps(options) {
    return this.#request("get_keymaps", options);
  }

  async setKeymap(settingsVersion, change) {
    if (typeof settingsVersion !== "string" || settingsVersion.length === 0) {
      throw new TypeError("Expected a settings version from getKeymaps");
    }
    return this.#request("set_keymap", { settings_version: settingsVersion, change });
  }

  listActions() {
    return this.#request("list_actions");
  }

  describeAction(id) {
    return this.#request("describe_action", { id });
  }

  executeAction(id, options) {
    return this.#request("execute_action", { origin: "node", ...options, id });
  }

  getActionsStatus(job) {
    return this.#request("get_actions_status", { job });
  }

  cancelAction(job) {
    return this.#request("cancel_action", { job });
  }

  /** Poll a script job. Failed and cancelled jobs are terminal results. */
  async waitForAction(job) {
    if (!Number.isSafeInteger(job) || job < 1) throw new RangeError("Expected a job number");
    for (;;) {
      const { tasks } = await this.getActionsStatus(job);
      if (tasks[0].state !== "running") return tasks[0];
      await delay(50);
    }
  }

  getContext(options) {
    return this.#request("get_context", options);
  }

  query(entity, options) {
    return this.#request("query", { ...options, entity });
  }

  reuseResource(revision, id, options) {
    return this.#request("reuse_resource", { ...options, id, revision });
  }

  protectResource(revision, id, value) {
    return this.#request("protect_resource", { id, revision, protected: value });
  }

  checkMedia(revision, id) {
    return this.#request("check_media", { revision, id });
  }

  readMediaPeaks(revision, options) {
    return this.#request("read_media_peaks", { ...options, revision });
  }

  setAudioInput(options) {
    return this.#request("set_audio_input", options);
  }

  audioRecording(request) {
    return this.#request("audio_recording", request);
  }

  midiRecording(request) {
    return this.#request("midi_recording", request);
  }

  midiInput(message) {
    return this.#request("midi_input", message);
  }

  prepareMedia(revision, options) {
    return this.#request("prepare_media", { ...options, revision });
  }

  collectProject(revision, options) {
    return this.#request("collect_project", { ...options, revision });
  }

  packProject(revision, options) {
    return this.#request("pack_project", { ...options, revision });
  }

  newFromTemplate(revision, id, path) {
    return this.#request("new_from_template", { revision, id, path });
  }

  recoverBackup(revision, id, path) {
    return this.#request("recover_backup", { revision, id, path });
  }

  keepDraft(revision) {
    return this.#request("keep_draft", { revision });
  }

  discardDraft(revision) {
    return this.#request("discard_draft", { revision });
  }

  async submitDraft(revision, title) {
    if (!nonempty(title)) throw new TypeError("Expected a nonempty proposal title");
    return this.#request("submit_draft", { revision, title });
  }

  async updateDraftProposal(revision, proposal_id, version, title) {
    requireProposal(proposal_id, version);
    if (!nonempty(title)) throw new TypeError("Expected a nonempty proposal title");
    return this.#request("update_draft_proposal", { revision, proposal_id, version, title });
  }

  async withdrawDraftProposal(revision, proposal_id, version) {
    requireProposal(proposal_id, version);
    return this.#request("withdraw_draft_proposal", { revision, proposal_id, version });
  }

  async savePackage(revision, message) {
    if (message !== undefined && typeof message !== "string") throw new TypeError("Expected a save message");
    return this.#request("save_package", { revision, message });
  }

  relinkMediaLink(revision, path, source) {
    return this.#request("relink_media_link", { revision, path, source });
  }

  editMedia(revision, options) {
    return this.#request("edit_media", { ...options, revision });
  }

  consolidate(revision, options) {
    return this.#request("consolidate", { ...options, revision });
  }

  freezeTrack(revision, options) {
    return this.#request("freeze_track", { ...options, revision });
  }

  thawTrack(revision, track) {
    return this.#request("thaw_track", { revision, track });
  }

  editClip(revision, options) {
    return this.#request("edit_clip", { ...options, revision });
  }

  editTrack(revision, options) {
    return this.#request("edit_track", { ...options, revision });
  }

  editNote(revision, options) {
    return this.#request("edit_note", { ...options, revision });
  }

  setTempo(revision, tempo) {
    return this.#request("set_tempo", { revision, tempo });
  }

  getParameter(address, beat) {
    return this.#request("get_parameter", { address, beat });
  }

  setParameter(revision, address, value, recordAt) {
    return this.#request("set_parameter", { revision, address, value, record_at: recordAt });
  }

  editPluginParameter(revision, { address, version, binding_id, change }) {
    return this.#request("edit_plugin_parameter", { revision, address, version, binding_id, change });
  }

  convertTime(position) {
    return this.#request("convert_time", position);
  }

  editTimeMap(revision, options) {
    return this.#request("edit_time_map", { ...options, revision });
  }

  previewCurveImport(request) {
    return this.#request("preview_curve_import", request);
  }

  previewCurveTransform(transform) {
    return this.#request("preview_curve_transform", { transform });
  }

  exportCurve(request) {
    return this.#request("export_curve", request);
  }

  importMidiControls(revision, path, track, options = {}) {
    return this.#request("import_midi_controls", { ...options, revision, path, track });
  }

  sampleCurve(address, position) {
    return this.#request("sample_curve", { ...position, address });
  }

  previewTransaction(revision, edits) {
    return this.#request("preview_transaction", { revision, edits });
  }

  async transaction(revision, edits, name) {
    if (name !== undefined && typeof name !== "string") throw new TypeError("Expected a transaction name");
    return this.#request("transaction", { revision, edits, name });
  }

  mergeTransaction(revision, edits, { preview, base }) {
    return this.#request("merge_transaction", { revision, edits, preview, base });
  }

  async proposeTransaction(revision, edits, title) {
    if (!nonempty(title)) throw new TypeError("Expected a nonempty proposal title");
    return this.#request("propose_transaction", { revision, edits, title });
  }

  listProposals() {
    return this.#request("list_proposals");
  }

  async resolveProposal(revision, proposal_id, accept, version) {
    if (!nonempty(proposal_id) || typeof accept !== "boolean") {
      throw new TypeError("Expected a proposal ID and an acceptance flag");
    }
    if (version !== undefined) requireId(version, "version");
    return this.#request("resolve_proposal", { revision, proposal_id, accept, version });
  }

  listChanges() {
    return this.#request("list_changes");
  }

  async undoChange(revision, { transaction_id, actor } = {}) {
    if (this.#binding) {
      if (actor !== undefined && actor !== this.#binding.actor_id) {
        throw new VeltoError("forbidden", "Cannot undo another actor's draft");
      }
      return this.#request("undo_change", { revision, transaction_id });
    }
    return this.#request("undo_change", { revision, transaction_id, actor });
  }

  async undo(revision, transaction_id) {
    if (this.#binding || transaction_id !== undefined) requireId(transaction_id, "status.undo_id");
    return this.#request("undo", { revision, transaction_id });
  }

  async redo(revision, transaction_id) {
    if (this.#binding || transaction_id !== undefined) requireId(transaction_id, "status.redo_id");
    return this.#request("redo", { revision, transaction_id });
  }

  listTransactions() {
    return this.#request("list_transactions");
  }

  listCommits() {
    return this.#request("list_commits");
  }

  async revertTransaction(revision, transaction_id, preview, resolutions) {
    requireId(transaction_id, "transaction_id");
    requirePreview(preview);
    return this.#request("revert_transaction", { revision, transaction_id, preview, resolutions: checkedResolutions(resolutions) });
  }

  async revertCommit(revision, commit, preview, resolutions) {
    if (!nonempty(commit)) throw new TypeError("Expected a commit ID");
    requirePreview(preview);
    return this.#request("revert_commit", { revision, commit, preview, resolutions: checkedResolutions(resolutions) });
  }

  async setSnapshotTag(name, commit) {
    if (!nonempty(name) || (commit !== null && !nonempty(commit))) {
      throw new TypeError("Expected a tag name and a commit ID or explicit null to delete");
    }
    return this.#request("set_snapshot_tag", { name, commit });
  }

  async restoreSnapshot(revision, commit, preview) {
    if (!nonempty(commit)) throw new TypeError("Expected a commit ID or tag");
    requirePreview(preview);
    return this.#request("restore_snapshot", { revision, commit, preview });
  }

  subscribeEvents(options) {
    return this.#request("subscribe_events", options);
  }

  getChanges(options) {
    return this.#request("get_changes", options);
  }

  unsubscribeEvents(subscription) {
    return this.#request("unsubscribe_events", { subscription });
  }
}
