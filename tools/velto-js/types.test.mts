// Compile with tsc --strict --noEmit --module nodenext. No engine is required.
import type { Edit, ParticipantClient, PianoKeyMap, PluginFormat, PluginParameter, ProcessingCapability, VeltoClient } from "./index.mjs";
import { connect, createManager } from "./index.mjs";

async function checkManagedSessions(managerPath: string, project: string, settings: string) {
  const manager = createManager({ managerPath });
  const session = await manager.openSession({ project, settings, desktop: false, media_dirs: ["D:\\Media"] });
  const { sessions } = await manager.listSessions();
  await manager.showSession(sessions[0].session_id);
  const client = await connect({ ...session, actor: "Reviewer" });
  const reader: "viewer" = client.binding.role;
  const credential: string = client.binding.credential;
  const peer = await connect({ ...session, actor: "Reviewer", credential, workspace: "independent" });
  const { participants } = await client.listParticipants();
  const me = participants.find(p => p.client_id === client.binding.client_id);
  // @ts-expect-error A participant list never distributes credentials.
  me?.credential;
  await client.followSelection(true, peer.binding.client_id);
  peer.close();
  const { follow } = await client.followSelection(true);
  if (follow && me?.tracks.length) await client.select(me.tracks[0]);
  const { revision } = await client.status();
  const snapshot = await client.get();
  snapshot.document.source.trim();
  snapshot.session_id.toUpperCase();
  // @ts-expect-error Participant snapshots exclude local preferences.
  snapshot.settings;
  // @ts-expect-error Participant snapshots exclude the settings path.
  snapshot.settings_file;
  // @ts-expect-error Participant snapshots exclude settings diagnostics.
  snapshot.settings_error;
  // @ts-expect-error Participant snapshots exclude MIDI ports.
  snapshot.midi_ports;
  // @ts-expect-error Participant snapshots exclude the media generation.
  snapshot.media_generation;
  const dirty: boolean = snapshot.package.dirty;
  const base: number = snapshot.draft.base_revision;
  const update = await client.sync(snapshot.revision);
  update.document?.source.trim();
  const changed: boolean = update.package.dirty !== dirty || update.draft.base_revision !== base;
  // @ts-expect-error Sync can omit an unchanged document.
  update.document.source;
  // @ts-expect-error Participant sync excludes local preferences.
  update.settings;
  // @ts-expect-error Only the engine chooses the caller's identity.
  await client.draftStatus({ actor_id: me?.actor_id });
  // @ts-expect-error The shared snapshot has no private draft.
  (await client.sharedSnapshot()).draft;
  // @ts-expect-error Discard requires the caller's revision.
  await client.discardDraft();
  // @ts-expect-error A draft proposal requires a title.
  await client.submitDraft(revision);
  // @ts-expect-error Publication takes no destination or identity override.
  await client.savePackage(revision, { actor: "other", path: project });
  // @ts-expect-error Participants cannot inspect realtime device ownership.
  await client.realtimeStatus();
  const edits = [{ op: "set_track", track: "keys", pan: 0.2 }] as const;
  if (me?.capabilities.includes("propose")) {
    // @ts-expect-error Every proposal requires a title.
    await client.proposeTransaction(revision, edits);
    const submitted = await client.proposeTransaction(revision, edits, "Pan keys");
    const list = await client.listProposals();
    const proposal = list.proposals.find(p => p.proposal_id === submitted.proposal_id);
    if (proposal?.can_reject && !proposal.can_accept) proposal.diff.trim();
  }
  if (me?.capabilities.includes("edit")) {
    const plan = await client.mergeTransaction(revision, edits, { preview: true });
    const committed = await client.mergeTransaction(revision, edits, { base: plan.base });
    const history = await client.listChanges();
    const change = history.changes.find(c => c.actor === me.actor_id && c.revision === committed.revision);
    change?.objects.map(object => object.toUpperCase());
    change?.blocked_reason?.trim();
    if (change?.can_undo && me.capabilities.includes("undo")) {
      await client.undoChange(history.revision, { transaction_id: change.transaction_id });
    }
  }
  // @ts-expect-error A merge commit requires the reviewed base.
  await client.mergeTransaction(revision, edits, { preview: false });
  // @ts-expect-error A merge preview must omit the base.
  await client.mergeTransaction(revision, edits, { preview: true, base: "other" });
  // @ts-expect-error Legacy access levels cannot grant permissions.
  await client.setParticipant(client.binding.actor_id, "write", ["keys"]);
  // @ts-expect-error Unknown capabilities cannot be requested.
  await client.setParticipant(client.binding.actor_id, "editor", [], ["administrator"]);
  // @ts-expect-error Target the connection using a string ID.
  await client.followSelection(true, 1);
  // @ts-expect-error Managed sockets cannot launch actions.
  await client.executeAction("velto.play");
  // @ts-expect-error Managed sockets cannot save arbitrary files.
  await client.packProject(revision, { path: "Copy.veltopack" });
  // @ts-expect-error No bind without a display name.
  await connect({ port: session.port, session_id: session.session_id });
  // @ts-expect-error Only the manager owns the control token.
  await connect({ port: session.port, session_id: session.session_id, actor: "Name", token: "private" });
  // @ts-expect-error Credentials require explicit managed routing.
  await connect({ port: session.port, credential });
  // @ts-expect-error Workspace selection requires a managed binding.
  await connect({ port: session.port, workspace: "shared" });
  // @ts-expect-error A role is not a workspace.
  await connect({ ...session, actor: "Reviewer", workspace: "editor" });
  client.close();
  await manager.closeSession(session.session_id);
}

async function checkDrafts(client: VeltoClient | ParticipantClient, action: "keep" | "discard" | "submit" | "save") {
  const status = await client.draftStatus();
  const workspace: "shared" | "independent" = status.workspace;
  const canSave: boolean = status.can_save;
  const behind: boolean = status.behind;
  if (behind) {
    const plan = await client.syncWorkspace(status.revision, true);
    if (plan.changed && plan.diff.length) return client.syncWorkspace(plan.revision, false);
  }
  const shared = await client.sharedSnapshot();
  if (status.shared_revision === shared.revision) shared.document.source.trim();
  if (action === "submit") {
    const proposed = await client.submitDraft(status.revision, "Review draft");
    return proposed.proposal_id.toUpperCase();
  }
  const result = action === "keep" ? await client.keepDraft(status.revision)
    : action === "discard" ? await client.discardDraft(status.revision)
    : await client.savePackage(status.revision, "Publish reviewed edits");
  const published: number = result.draft.shared_revision;
  return result.revision;
}

async function checkWorkspaceHistory(client: ParticipantClient, direct: VeltoClient) {
  const { revision, status } = await client.status();
  if (status.undo_id !== null) await client.undo(revision, status.undo_id);
  if (status.redo_id !== null) await client.redo(revision, status.redo_id);
  // @ts-expect-error Managed undo must identify the observed step.
  await client.undo(revision);
  // @ts-expect-error Managed redo must identify the observed step.
  await client.redo(revision);
  // @ts-expect-error An empty stack has no numeric transaction ID.
  await client.undo(revision, null);
  await direct.undo(revision);
  await direct.redo(revision, 42);
  const { transactions } = await client.listTransactions();
  const step = transactions.find(row => row.applied && row.actor_id !== client.binding.actor_id);
  if (step) {
    step.name.trim();
    const plan = await client.revertTransaction(revision, step.id, true);
    const conflict = plan.conflicts[0];
    if (conflict) {
      const manual = conflict.original + conflict.current;
      await client.revertTransaction(plan.revision, step.id, false, { [conflict.id]: { manual } });
    }
  }
  const { commits } = await client.listCommits();
  const commit = commits.find(row => row.tags.includes("review"));
  if (commit) {
    commit.message.trim();
    const same: boolean = commit.author === commit.committer;
    const plan = await client.revertCommit(revision, commit.id, true);
    await client.revertCommit(plan.revision, commit.id, false, { a: "current", b: "original" });
    await client.setSnapshotTag("approved", commit.id);
    const restore = await client.restoreSnapshot(revision, commit.id, true);
    if (restore.changed) restore.diff.trim();
    await client.setSnapshotTag("approved", null);
  }
  // @ts-expect-error A preview flag is required to distinguish reads from writes.
  await client.syncWorkspace(revision);
  // @ts-expect-error Selective undo's string IDs cannot target a workspace transaction.
  await client.revertTransaction(revision, "tx-1", true);
  // @ts-expect-error Conflict choices require an explicit side or manual text.
  await client.revertCommit(revision, "base", false, { line: "ours" });
  // @ts-expect-error Tag deletion requires an explicit null target.
  await client.setSnapshotTag("review");
}

async function checkProposalVersions(client: ParticipantClient) {
  const { revision, proposals } = await client.listProposals();
  for (const proposal of proposals) {
    if (proposal.kind !== "draft") continue;
    const { proposal_id, version } = proposal;
    proposal.versions.map(entry => [entry.version, entry.title, entry.diff, entry.shared_revision]);
    if (proposal.can_accept) {
      const receipt = await client.resolveProposal(revision, proposal_id, true, version);
      receipt.versions?.map(entry => entry.diff);
    }
  }
  const submitted = await client.submitDraft(revision, "Review");
  const updated = await client.updateDraftProposal(revision, submitted.proposal_id, submitted.version, "Update");
  const result = await client.withdrawDraftProposal(revision, updated.proposal_id, updated.version);
  const withdrawn: true = result.withdrawn;
  const current: number = result.version;
  result.versions.map(entry => entry.diff);
  // @ts-expect-error Withdrawal requires the inspected proposal version.
  await client.withdrawDraftProposal(revision, submitted.proposal_id);
  // @ts-expect-error A draft version must be numeric.
  await client.resolveProposal(revision, submitted.proposal_id, false, "1");
}

async function checkDesktopCreation(managerPath: string) {
  const manager = createManager({ managerPath });
  const created = await manager.openSession({ project: "D:\\Projects\\New.veltopack", desktop: true, create: true });
  const reused: false = created.reused;
  // @ts-expect-error A desktop creation never returns an owner credential.
  created.credential;
}

async function checkHeadlessCreation(managerPath: string, project: string, actorId: string) {
  const manager = createManager({ managerPath });
  // @ts-expect-error Claiming ownership requires exclusive creation.
  await manager.openSession({ project, desktop: false, claim_owner: true });
  // @ts-expect-error Desktop opens cannot claim ownership.
  await manager.openSession({ project, desktop: true, create: true, claim_owner: true });
  // @ts-expect-error Session listings never contain credentials.
  (await manager.listSessions()).sessions[0].credential;
  const session = await manager.openSession({ project, desktop: false, create: true, claim_owner: true });
  const client = await connect({ ...session, actor: "Composer", credential: session.credential, workspace: "shared" });
  const { revision } = await client.get();
  const commit = await client.transaction(revision, [
    { op: "set_tempo", tempo: 112 }, { op: "edit_track", action: "add", name: "Lead" },
  ], "Add lead");
  await client.setParticipant(actorId, "editor", [], ["edit", "undo", "save"]);
  const grant = await client.setParticipant(actorId, "contributor", ["keys"], ["edit"]);
  await client.setParticipant(grant.actor_id, "reviewer", undefined, []);
  const decision = await client.resolveProposal(commit.revision, "proposal", false);
  if (!decision.accepted) {
    const unchanged: false = decision.changed;
  }
  await client.setParticipant(actorId, "revoked");
  client.close();
}

async function checkInstrumentParts(client: VeltoClient) {
  const { revision, parts } = await client.listPluginDevices();
  const instance = "rack";
  const rows = parts.filter(part => part.instance === instance);
  for (const row of rows) row.mixer_insert?.toFixed();
  await client.previewTransaction(revision, [{ op: "set_instrument_parts", instance, parts: rows }]);
  await client.setInstrumentParts(revision, instance, rows);
}

async function checkPianoKeyMaps(client: VeltoClient) {
  const { revision, items } = await client.query("tracks", { fields: ["id", "key_maps"] });
  const map: PianoKeyMap = items[0].key_maps?.instances.synth ?? {
    keys: [{ midi: 24, name: "Short", color: [120, 170, 210], comment: "Low key", keyswitch: true }],
  };
  await client.previewTransaction(revision, [
    { op: "set_key_map", track: items[0].id, instance: "synth", map },
    { op: "set_key_map", track: items[0].id, map: { keys: [] } },
  ]);
  // @ts-expect-error A key color needs three RGB components.
  const invalid: PianoKeyMap = { keys: [{ midi: 72, color: [0, 0] }] };
}

async function checkKeymaps(client: VeltoClient) {
  const preset = {
    schema: 1, id: "custom", version: 1, name: "Custom",
    mouse: [{ id: "insert", key: "left", command: "note.create_at_pointer", when: "mouseTarget == empty_roll" }],
    keys: [{ id: "inspect", key: "Ctrl+K Ctrl+I", command: "user.uninstalled", when: "" }],
  } as const;
  const plan = await client.getKeymaps({ preset, keep_switches: false, flatten: true });
  const matches = await client.getKeymaps({ id: "custom", key: "Ctrl+K Ctrl+I", command: "user.uninstalled" });
  for (const { id, when, tap_hold } of matches.preview.keys) {
    id.toUpperCase();
    when.trim();
    tap_hold?.threshold_ms.toFixed();
    plan.unavailable.includes(id);
  }
  await client.getKeymaps({ preset: plan.preset });
  const { settings_version } = plan;
  if (settings_version !== null) {
    const saved = await client.setKeymap(settings_version, { action: "save", preset });
    const cleared = await client.setKeymap(saved.settings_version, { action: "replace", keys: [] });
    const reset = await client.setKeymap(cleared.settings_version, { action: "reset", binding: "inspect" });
    const apply = await client.setKeymap(reset.settings_version, { action: "switch", id: preset.id, scope: "mouse" });
    const mouse = plan.mouse_preview.keys.filter(b => !plan.mouse_unavailable.includes(b.id));
    const edit = await client.setKeymap(apply.settings_version, { action: "replace_mouse", mouse });
    await client.setKeymap(edit.settings_version, { action: "reset", scope: "mouse", binding: "insert" });
    // @ts-expect-error Mouse edits require an explicit list, including when clearing it.
    await client.setKeymap(edit.settings_version, { action: "replace_mouse" });
    // @ts-expect-error An unrecognized scope must not select both devices.
    await client.setKeymap(edit.settings_version, { action: "switch", id: edit.active_mouse, scope: "all" });
  }
  // @ts-expect-error A preview selects either a stored ID or an inline preset.
  await client.getKeymaps({ id: "custom", preset });
  // @ts-expect-error A project revision is not a settings version.
  await client.setKeymap(1, { action: "reset" });
  // @ts-expect-error Reads without a settings version cannot authorize a write.
  await client.setKeymap(settings_version, { action: "reset" });
  // @ts-expect-error Binding IDs are required for replacements.
  await client.setKeymap("token", { action: "replace", keys: [{ key: "I", command: "user.uninstalled" }] });
  // @ts-expect-error A replacement must explicitly supply its ordered keys.
  await client.setKeymap("token", { action: "replace" });
  // @ts-expect-error Keymap writes stay outside the project transaction.
  await client.transaction(1, [{ op: "set_keymap", settings_version: "token", change: { action: "reset" } }]);
}

async function checkTakeClockAndMediaPages(client: VeltoClient) {
  const { revision, media_generation, document, status, settings_file } = await client.get();
  settings_file.trim();
  if (!document.project) return;
  const options = { clip_uid: "lead:take", start: 0, end: 4, columns: 2000, media_generation };
  const page = await client.readMediaPeaks(revision, options);
  if (page.next_offset !== null) {
    await client.readMediaPeaks(revision, { ...options, offset: page.next_offset });
  }
  const project_id = document.project.id;
  const targets = [{ track: "lead", clip_uid: "lead:guide" }];
  const base = { project_id, revision, targets };
  const take = await client.midiRecording({ ...base, action: "start", count_in_beats: 2, follow_transport: true });
  if (take.waiting) take.count_in_remaining.toFixed();
  await client.midiRecording({ action: "cancel", take_id: take.take_id });
  const cc = { action: "cc", channel: 1, controller: 11, value: 100, target: "lead",
    source: "trace", window: "main", trigger_id: "cc" } as const;
  const saved = await client.midiRecording({ ...base, action: "commit", beat: 0, loop_range: { start: 0, end: 2 },
    time_us: 800000, events: [{ ...cc, time_us: 0 }] });
  const input = status.devices.settings.input;
  if (input && (await client.audioRecording({ action: "status" })).allowed) {
    await client.setAudioInput({ armed: true, input, track: "lead" });
    const recording = await client.audioRecording({ action: "start", revision: saved.revision, project_id,
      track: "lead", input, beat: 0, count_in_beats: 2 });
    await client.audioRecording({ action: "cancel", take_id: recording.take_id });
    await client.setAudioInput({ armed: false });
  }
  // @ts-expect-error The shared playhead supplies the start position.
  await client.midiRecording({ ...base, action: "start", follow_transport: true, beat: 0 });
  // @ts-expect-error Batch messages require an offset in microseconds.
  await client.midiRecording({ ...base, action: "commit", beat: 0, time_us: 800000, events: [cc] });
  // @ts-expect-error Audio and MIDI take identifiers cannot be interchanged.
  await client.audioRecording({ action: "cancel", take_id: take.take_id });
  // @ts-expect-error A release follows its press, never a replacement target.
  await client.midiInput({ action: "note_off", source: "a", window: "b", trigger_id: "c", target: "lead" });
}

async function collectProject(client: VeltoClient, revision: number, path: string) {
  const plan = await client.collectProject(revision, { path });
  plan.files.map(file => [file.path, file.source, file.bytes, file.fingerprint]);
  const result = await client.collectProject(revision, { path, preview_id: plan.preview_id });
  if (result.created) result.project_id.toUpperCase();
  const link = await client.collectProject(revision, { path, media_mode: "symlink" });
  const target = path + ".veltopack";
  const pack = await client.packProject(revision, { path: target, media_mode: "copy" });
  await client.packProject(revision, { path: target, media_mode: pack.media_mode, preview_id: pack.preview_id });
  const saved = await client.savePackage(revision);
  if (saved.saved) saved.package.path.toUpperCase();
  const fromTemplate = await client.newFromTemplate(revision, "template", "Draft.veltopack");
  if (fromTemplate.created) fromTemplate.project.toUpperCase();
  const recovered = await client.recoverBackup(revision, "backup", "Recovered.veltopack");
  recovered.path.toUpperCase();
  const file = link.files[0];
  const repaired = await client.relinkMediaLink(revision, file.path, file.source);
  repaired.file.fingerprint.toUpperCase();
  if ((await client.realtimeStatus()).can_sleep) await client.setRealtimeMode("sleeping");
  // @ts-expect-error Media collection never moves originals.
  await client.collectProject(revision, { path, media_mode: "move" });
  // @ts-expect-error A package request is separate from project edits.
  await client.transaction(revision, [{ op: "pack_project", path }]);
  // @ts-expect-error A file operation cannot run in an edit batch.
  await client.transaction(revision, [{ op: "collect_project", path }]);
}

async function checkMediaPreparation(client: VeltoClient) {
  if (!(await client.describe()).tools.some(tool => tool.name === "prepare_media")) return;
  const { revision, items: [source] } = await client.query("media", { fields: ["id", "path", "prepared"] });
  const { id, path } = source;
  const prepared: boolean = source.prepared;
  if (!prepared) {
    const result = await client.prepareMedia(revision, { action: "load", id, path });
    if (result.prepared) {
      result.frames.toFixed();
      result.sample_rate.toFixed();
      await client.prepareMedia(result.revision, { action: "unload", id });
      await client.prepareMedia(revision, { action: "load", id, path, fingerprint: result.fingerprint });
    }
  }
  const page = await client.query("clips", { fields: ["uid", "unsupported_processing"] });
  for (const clip of page.items) {
    const missing: ProcessingCapability[] | null = clip.unsupported_processing;
    if (missing?.includes("warp")) return;
  }
  // @ts-expect-error Loading requires the declared path.
  await client.prepareMedia(revision, { action: "load", id });
  // @ts-expect-error Unloading only identifies the source.
  await client.prepareMedia(revision, { action: "unload", id, path });
  // @ts-expect-error Preparation is session state, outside project transactions.
  await client.transaction(revision, [{ op: "prepare_media", action: "unload", id }]);
  // @ts-expect-error Preparation is absent from project declarations.
  (await client.get()).document.project?.media?.[0].prepared;
}

async function reorder(client: VeltoClient) {
  const { plugin_parameters, plugin_editor, plugin_hosts, plugin_discovery } = await client.listCapabilities();
  const editorFormats: PluginFormat[] = plugin_editor.formats;
  const discoveryFormats: PluginFormat[] = plugin_discovery.formats;
  // @ts-expect-error Editor capabilities describe all supported formats.
  void plugin_editor.format;
  // @ts-expect-error Discovery capabilities describe all supported formats.
  void plugin_discovery.format;
  const readOnly: false = plugin_parameters.native_window.writable;
  const embedded: "win32_embedded" | "cocoa_embedded" | "unavailable" = plugin_hosts.formats.clap.editor_api;
  const vst2Editor: typeof embedded = plugin_hosts.formats.vst2.editor_api;
  const captureFormat: "vst3" | undefined = plugin_editor.auto_save.formats[0];
  void [readOnly, embedded, vst2Editor, captureFormat, editorFormats, discoveryFormats];
  if (plugin_parameters.edit.version !== 1) return;
  const { revision, parameter: { edit, address } } = await client.getParameter("plugin:fx:modules.order");
  if (!edit?.actions.includes("move_item")) return;
  const { version, binding_id } = edit;
  const change = { action: "move_item", id: "a", position: 0 } as const;
  await client.previewTransaction(revision, [{ op: plugin_parameters.edit.operation, address, version, binding_id, change }]);
  await client.editPluginParameter(revision, { address, version, binding_id, change });
  // @ts-expect-error A version alone cannot identify a binding.
  await client.editPluginParameter(revision, { address, version, change });
}

async function checkMedia(client: VeltoClient) {
  const catalog = await client.describe();
  const fields = catalog.tools.find(tool => tool.name === "edit_clip")?.inputSchema.properties;
  if (!fields?.gain_db) return;
  const { revision, items: [source] } = await client.query("media", { filter: { id: "take" } });
  await client.checkMedia(revision, source.id);
  const { items: [row] } = await client.query("resources", { filter: { id: "media:take" } });
  const retained = row.media_versions?.find(v => v.version === row.recording_version);
  const frames: number | null | undefined = retained?.frames;
  void frames;
  const pinned = await client.protectResource(revision, row.id, true);
  await client.reuseResource(pinned.revision, row.id, { version: row.version });
  const selection = { tracks: ["keys"], range: { start: 1, end: 4 } };
  const { selection: { clip_uids } } = await client.getContext({ selection, fields: ["selection"] });
  const { items } = await client.query("clips", {
    filter: { media_id: source.id, clip_uids }, fields: ["uid", "track", "media", "pattern", "source_frames"],
  });
  const [clip] = items;
  // @ts-expect-error Clip rows only include requested fields.
  clip.media_id;
  // @ts-expect-error Media rows have no MIDI pattern.
  await client.query("media", { fields: ["pattern"] });
  if (!clip.media) return;
  const { source_frames } = clip;
  if (source_frames && source_frames.end <= source_frames.start) throw new Error("Invalid source interval");
  const { subscription } = await client.subscribeEvents({ topics: ["media", "clip"] });
  await client.unsubscribeEvents(subscription);
  const target = { track: clip.track, clip: clip.uid };
  const warp = [{ id: "hit", seconds: 0.7, source_seconds: 0.5 }];
  await client.editClip(revision, { action: "update", ...target, warp, pitch_semitones: -2, stretch_ratio: 1.25 });
  await client.setParameter(revision, `clip:${clip.uid}:warp`, warp);
  await client.editClip(revision, { action: "update", ...target, warp_edit: { action: "add", id: "late", beat: 3, source_frame: 48000 } });
  await client.editClip(revision, { action: "update", ...target, warp_edit: { action: "update", id: "hit", seconds: 1 } });
  const mapped = await client.convertTime({ clip: clip.uid, local_seconds: 0.7 });
  if (mapped.source_frame != null) await client.convertTime({ clip: clip.uid, source_frame: mapped.source_frame });
  // @ts-expect-error A source position belongs to a placement.
  await client.convertTime({ source_frame: 10 });
  // @ts-expect-error An anchor edit takes one unit per axis.
  await client.editClip(revision, { action: "update", ...target, warp_edit: { action: "add", id: "hit", beat: 1, seconds: 1, source_seconds: 1 } });
  // @ts-expect-error Replace the list or edit one point.
  await client.editClip(revision, { action: "update", ...target, warp, warp_edit: { action: "delete", id: "hit" } });
  // @ts-expect-error Pitch on a media placement uses pitch_semitones.
  await client.editClip(revision, { action: "update", ...target, transpose: 2, pitch_semitones: 2 });
  const edits: Edit[] = [
    { op: "edit_media", action: "relink", id: source.id, path: source.path },
    { op: "edit_clip", action: "trim", ...target, ...selection.range },
    { op: "edit_clip", action: "update", ...target, fade_in_seconds: 0.02, fade_out_shape: "s_curve",
      reverse: false, envelope: [{ id: "intro", seconds: 0, gain_db: -3, curve: "hold" }] },
    { op: "edit_clip", action: "slip", ...target, offset_seconds: clip.media.offset_seconds },
    { op: "edit_clip", action: "duplicate", ...target, start: 5, gain_db: -4 },
  ];
  if (source.sample_rate && source.frames) {
    edits.push({ op: "edit_clip", action: "add", track: clip.track, media_id: source.id,
      offset_frames: 0, duration_frames: Math.min(source.frames, source.sample_rate) });
  }
  const preview = await client.previewTransaction(revision, edits);
  for (const item of preview.project.tracks[0].clips) {
    if (item.media) item.media.source.toUpperCase();
    else item.pattern.toUpperCase();
  }
  const address = `clip:${clip.uid}:gain_db`;
  const { value } = await client.getParameter(address);
  await client.setParameter(revision, address, value);
  await client.setParameter(revision, `clip:${clip.uid}:fade_in_shape`, "equal_power");
  await client.setParameter(revision, `clip:${clip.uid}:envelope`, [{ id: "start", seconds: 0, gain_db: -3 }]);
  const points = await client.query("automation", { filter: { clip: clip.uid, parameter: "gain_db" } });
  points.items.filter(p => p.beat === null && p.seconds !== undefined);
  await client.editMedia(revision, { action: "add", id: "new", path: "take.wav", sample_rate: 48000, frames: 96000 });
  await client.editMedia(revision, { action: "add", id: "placed", path: "take.wav", placement: { track: "keys", start: 4 } });
  const queued = await client.consolidate(revision, {
    clips: ["keys:take"], start: 0, end: 4, path: "joined.wav", sample_rate: 48000,
  });
  queued.status.exports.find(job => job.id === queued.jobs[0])?.consolidation?.committed_revision;
  const frozen = await client.freezeTrack(revision, { track: "keys" });
  // @ts-expect-error Frozen media belongs to the package.
  await client.freezeTrack(revision, { track: "keys", path: "keys.wav" });
  frozen.status.exports.find(job => job.id === frozen.jobs[0])?.consolidation?.freeze_track;
  const tracks = await client.query("tracks", { filter: { frozen: true } });
  if (tracks.items.length) await client.thawTrack(tracks.revision, tracks.items[0].id);
  // @ts-expect-error Freeze cannot request plug-in execution.
  await client.freezeTrack(revision, { track: "keys", request_plugin_hosts: true });
  // @ts-expect-error Consolidation is a separate export, never a transaction edit.
  edits.push({ op: "consolidate", clips: ["keys:take"], start: 0, end: 4, path: "joined.wav" });
  await client.editClip(revision, { action: "crossfade", ...target, other_clip: "keys:next", shape: "equal_power" });
  // @ts-expect-error File checks are separate from project edits.
  edits.push({ op: "check_media", id: source.id });
  // @ts-expect-error Relinking requires a path.
  await client.editMedia(revision, { action: "relink", id: source.id });
  // @ts-expect-error A source frame count needs its declared sample rate.
  await client.editMedia(revision, { action: "add", id: "take", path: "a.mock", frames: 96000 });
  // @ts-expect-error Use one unit per duration.
  await client.editClip(revision, { action: "update", ...target, length: 2, duration_seconds: 1 });
  // @ts-expect-error A slip needs a source position.
  await client.editClip(revision, { action: "slip", ...target });
  // @ts-expect-error Trim requires the exclusive end beat.
  edits.push({ op: "edit_clip", action: "trim", ...target, start: 1 });
}

async function checkPlugins(client: VeltoClient) {
  const status = await client.listPluginHosts();
  const available: boolean = status.formats.vst2;
  const diagnostic: string | null = status.format_diagnostics.vst2;
  const capabilities = await client.listCapabilities();
  const ports = capabilities.plugin_hosts.formats.vst2;
  const sidechains: 0 = ports.auxiliary_inputs;
  const bridge: false = ports.requires_bridge;
  const automation: string = capabilities.plugin_parameters.vst2_automation.address;
  const catalog = await client.listPlugins();
  const formats: PluginFormat[] = catalog.modules.map(module => module.format);
  const provider: PluginParameter["provider"] = "vst2";
  void [available, diagnostic, sidechains, bridge, automation, formats, provider];

  const group = status.hosts[0];
  const { instance, editor_open, state_history, parameters, tail_frames } = group.instances[0];
  const ids: number[] = parameters.filter(p => p.automatable).map(p => p.id);
  const notifications: boolean = state_history === "notified_gestures";
  const manualCapture: boolean = group.instances[0].can_save_state;
  const canEnable: boolean = group.instances[0].can_auto_save;
  const version: string | null = group.instances[0].plugin_version;
  const mapped = await client.query("parameters", { filter: { instance_id: instance },
    fields: ["generation", "value_source", "normalized_value", "plugin_version", "address", "writable"] });
  for (const row of mapped.items) {
    if (row.value_source === "editor_range") continue;
    if (row.value_source !== "host_controller" || row.generation !== group.generation) continue;
    if (row.plugin_version === version) row.normalized_value?.toFixed(4);
  }
  const inactive: string[] = status.inactive.map(p => p.instance);
  void [ids, notifications, manualCapture, canEnable, inactive, tail_frames];
  const fallback: "dry" | "silence" = status.failed[0].fallback;
  // @ts-expect-error Native host control is unavailable to this client.
  await client.controlPluginHost({ instance, action: "start" });
  // @ts-expect-error Public status excludes native input.
  group.instances[0].keys;
  const { revision, items } = await client.query("parameters", { filter: { instance_id: instance } });
  for (const row of items) {
    const { parameter, beat } = await client.getParameter(row.address);
    const offline: null = beat;
    if (parameter.provider === "window") {
      const generation: number | null | undefined = parameter.editor_generation;
      if (generation == null) continue;
    }
    if (parameter.type === "curve" && parameter.writable) {
      const first: number = parameter.value[0].x;
      await client.setParameter(revision, parameter.address, parameter.value);
    }
    if (row.type === "string" && row.writable) {
      const limit: number = row.max_bytes;
      await client.setParameter(revision, row.address, row.value);
    }
    // @ts-expect-error Offline adapter reads do not take a beat.
    await client.getParameter(row.address, 1);
    // @ts-expect-error Offline adapter writes cannot record automation.
    await client.setParameter(revision, row.address, row.value, 1);
  }
  const page = await client.query("parameters", {
    filter: { address: "plugin:fx:mix" }, fields: ["provider", "param_id", "step"],
  });
  const step: number | null = page.items[0].step;
  // @ts-expect-error Only requested fields are returned.
  page.items[0].value;
}

async function checkClient(client: VeltoClient) {
  const snapshot = await client.get();
  const build: string = snapshot.build.id;
  const desktop: boolean = snapshot.midi_ports.desktop;
  const automatic: boolean = snapshot.midi_ports.auto_connect;
  const inputs: number = snapshot.midi_ports.remembered.length;
  const tails: number[] = snapshot.status.exports.map(job => job.tail_frames);
  void [build, desktop, automatic, inputs, tails];
  const page = await client.query("notes", { fields: ["track", "id", "clip"], limit: 1 });
  const [note] = page.items;
  // @ts-expect-error Projected rows omit unrequested fields.
  note.velocity;
  // @ts-expect-error Tracks have no note velocity column.
  await client.query("tracks", { fields: ["velocity"] });
  const selection = { track: note.track, clip: note.clip, note_ids: [note.id] };
  const ctx = await client.getContext({ selection, fields: ["selection"] });
  // @ts-expect-error The graph was omitted from this snapshot.
  ctx.graph;
  const edits: Edit[] = ctx.selection.notes.map(n => ({
    op: "edit_note", action: "update", track: n.track, clip: n.clip_uid, note_id: n.id, velocity: 99,
  }));
  const { items: parameters } = await client.query("parameters", { filter: { automatable: true } });
  const { address } = parameters[0];
  const { value } = await client.getParameter(address, 0);
  const { items: curves } = await client.query("curve_instances");
  for (const curve of curves) {
    const position = curve.domain.unit === "velocity" ? { note_id: note.id } : { beat: 0 };
    const result = await client.sampleCurve(curve.target, position);
    if (result.source === curve.source) edits.push({ op: "edit_curves",
      changes: [{ action: "update_instance", id: curve.id, from: curve.transform.from }] });
  }
  if (typeof value === "number") {
    edits.push({ op: "set_parameter", address, value, record_at: 1.5 });
    edits.push({ op: "edit_automation", address, action: "add", beat: 2, value, curve: "hold" });
  }
  const devices = await client.listPluginDevices();
  await client.editPluginDevice(devices.revision, {
    action: "add", track: "keys", format: "vst2", class_id: "F123ABCD",
  });
  for (const editor of Object.values(devices.editors)) {
    const active: boolean = editor.auto_save && !editor.auto_save_pending;
    const failure: string | null = editor.auto_save_error;
    void [active, failure];
  }
  const assigned: (string | null)[] = devices.devices.map(d => d.preset_version);
  const detached: string[] = devices.unplaced.map(d => d.preset_version);
  void [assigned, detached];
  for (const { instance_id: instance } of devices.devices) {
    await client.editPluginDevice(devices.revision, { action: "annotate", instance });
    await client.editPluginDevice(devices.revision, { action: "bypass", instance, bypassed: true });
    // @ts-expect-error Project edits cannot approve native execution.
    await client.editPluginDevice(devices.revision, { action: "delete", instance, load_authorized: true });
  }
  const { project } = await client.getContext({ fields: ["project"] });
  const { graph } = await client.getContext({ fields: ["graph"] });
  if (graph) {
    const levels: string[][] = graph.channel_levels;
    void levels;
  }
  graph?.edges.filter(e => e.kind === "send" && e.tap === "pre");
  edits.push({ op: "edit_routing", track: "keys", kind: "insert",
    action: "add", id: "key", position: 0, latency_frames: 64 });
  edits.push({ op: "edit_routing", track: "kick", kind: "send", action: "add",
    id: "control", target: "keys:key", tap: "post", gain_db: -6 });
  edits.push({ op: "edit_routing", track: "kit", kind: "send", action: "add",
    id: "snare", target: "keys:key:2", tap: "sampler:1" });
  // @ts-expect-error Auxiliary outputs start at one.
  edits.push({ op: "edit_routing", track: "kit", kind: "send", action: "add", target: "bus", tap: "sampler:0" });
  // @ts-expect-error A new send needs a stable target.
  edits.push({ op: "edit_routing", track: "keys", kind: "send", action: "add" });
  if (project && !project.id_persisted) edits.push({ op: "persist_project_id" });
  const time = await client.convertTime({ bar: 2, beat_in_bar: 1.5 });
  const initial_meter = { meter: [7, 8], groups: [2, 2, 3], accents: [3, 2, 2] } as const;
  await client.editTimeMap(time.revision, { initial_meter });
  edits.push({ op: "edit_time_map", initial_meter, changes: [
    { action: "add", id: "later", bar: 3, meter: time.meter, groups: time.groups, accents: time.accents },
  ] });
  // @ts-expect-error An edit needs an initial meter or point changes.
  await client.editTimeMap(time.revision, {});
  await client.convertTime({ frame: time.frame, sample_rate: time.sample_rate });
  // @ts-expect-error Specify exactly one time coordinate.
  await client.convertTime({ beat: 1, seconds: 1 });
  edits.push({ op: "edit_time_map", changes: [{ id: "rise", action: "add",
    bar: time.bar, tempo: 130, curve: "linear" }] });
  const preview = await client.previewTransaction(ctx.revision, edits);
  if (project && project.id !== preview.project.id) throw new Error("Unexpected project ID");
  if (preview.project.tracks.length && preview.changed) {
    const result = await client.transaction(preview.revision, edits);
    await client.undo(result.revision);
    // @ts-expect-error Only previews return the proposed source.
    result.source;
  }
  const start = await client.executeAction("user.probe", { selection, revision: page.revision });
  if (start.job !== undefined) {
    const task = await client.waitForAction(start.job);
    if (task.state === "failed") throw new Error(task.error);
  }
  const changes = await client.getChanges();
  if (!changes.rate_limited && changes.truncated) await client.get();
}

async function checkCurveTransfer(client: VeltoClient, note_id: string) {
  const { revision, paths, changes } = await client.previewCurveImport({
    input: { format: "points", points: [[0, 1], [1, 0]] },
    options: {
      x: { grid: { kind: "regular", interval: { kind: "note", denominator: 8, modifier: "triplet" } } },
      y: { grid: { kind: "allowed", values: [0, 0.5, 1] } },
    },
    targets: [{ target: "midi:keys:1:cc:11" }],
  });
  const { source } = paths[0];
  const brush = await client.exportCurve({ format: "preset", source });
  if ("text" in brush) await client.previewCurveImport({ input: { format: "preset", text: brush.text } });
  const points = source.points.map(({ id, beat: x, value: y }) => ({ id, x, y }));
  await client.previewCurveTransform({ kind: "resample", points, interval: { kind: "beats", step: 1 } });
  const placement = changes.find(c => c.action === "add_instance");
  if (placement?.action !== "add_instance") return;
  const { id, target } = placement.instance;
  changes.push(
    { action: "set_chain", id, chain: [{ id: "flip", enabled: true, effect: { op: "invert" } }] },
    { action: "save_preset", id, preset: "mirror" },
    { action: "bind_note", id, note_id },
  );
  await client.previewTransaction(revision, [{ op: "edit_curves", changes }]);
  await client.query("curve_presets", { fields: ["id", "chain"] });
  await client.sampleCurve(target, { beat: 1, note_id });
  await client.previewCurveImport({
    input: { format: "png", path: "profile.png" },
    options: { png: { min_alpha: 128, color: [127, 10, 40], tolerance: 20, largest_only: true } },
  });
  // @ts-expect-error PNG input requires a file, not an inline string.
  await client.previewCurveImport({ input: { format: "png", text: "invalid" } });
  // @ts-expect-error File and inline sources are mutually exclusive.
  await client.previewCurveImport({ input: { format: "svg", path: "a.svg", text: "M0,0" } });
  // @ts-expect-error Every stage needs its identity.
  changes.push({ action: "set_chain", id, chain: [{ enabled: true, effect: { op: "invert" } }] });
}

async function checkSourceAndHistory(client: VeltoClient) {
  const { offset_encoding } = await client.sourceLanguage({ method: "initialize" });
  const encoding: "utf-8" = offset_encoding;
  const draft = { version: 1, source: "velto 1" };
  const { diagnostics } = await client.sourceLanguage({ method: "open", ...draft });
  const { items } = await client.sourceLanguage({ method: "completion", ...draft, offset: 1 });
  // @ts-expect-error A hover position must be provided explicitly.
  await client.sourceLanguage({ method: "hover", ...draft });
  const { status, history } = await client.undo(3);
  const nextStep: number | null = status.redo_id;
  return [encoding, diagnostics[0]?.message, items[0]?.text, nextStep, history.edit.targets];
}
