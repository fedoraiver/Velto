import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { hash, stable, identity, safePath, inventory, entries, environment, status, git, readHash, fail } from './workspace.mjs';

export function init(root, scope, base) {
  const who = identity(root);
  const initialStatus = status(root);
  scope = scope.map(s => { safePath(who.root, s); return path.relative(who.root, path.resolve(who.root, s)).split(path.sep).join('/'); });
  if (scope.includes('')) scope = [];
  // Before the first commit, the frozen working files are the only available baseline.
  const resolvedBase = base ? git(root, ['rev-parse', '--verify', '--end-of-options', `${base}^{commit}`]).trim() : who.head;
  const id = `${new Date().toISOString().replace(/[:.]/g, '-')}-${crypto.randomUUID()}`;
  const relative = `tmp/review-docs/sessions/${id}`;
  safePath(root, relative, { noLinks: true });
  const directory = path.join(root, relative);
  const documents = inventory(root, scope);
  for (const requested of scope) if (!documents.some(d => inScopeForRequest(d.path, requested))) fail(`The scope does not exist or contains no documents: ${requested}`);
  if (!documents.some(d => d.inScope)) fail('The scope contains no maintained documents for content review. Use the relevant maintenance entry points for generated files and licenses.');
  fs.mkdirSync(directory, { recursive: true });
  const capturedEnvironment = environment(root, scope);
  const snapshots = Object.fromEntries(documents.filter(d => d.inScope && d.hash !== null).map(d => {
    const bytes = fs.readFileSync(safePath(root, d.path));
    if (hash(bytes) !== d.hash) fail(`Document changed during init: ${d.path}`);
    return [d.path, bytes.toString('base64')];
  }));
  if (stable(initialStatus) !== stable(status(root)) || stable(capturedEnvironment) !== stable(environment(root, scope))) fail('Worktree inputs changed during init. Create a new session.');
  const baseline = { schemaVersion: 1, id, createdAt: new Date().toISOString(), ...who, base: resolvedBase,
    baseArgument: base || null, scope, initialStatus, documents, readingEntries: entries(root, documents.filter(d => d.inScope)),
    environment: capturedEnvironment, snapshots };
  const bytes = `${stable(baseline)}\n`;
  fs.writeFileSync(path.join(directory, 'baseline.json'), bytes, { flag: 'wx' });
  fs.writeFileSync(path.join(directory, 'events.jsonl'), '', { flag: 'wx' });
  fs.writeFileSync(path.join(directory, 'head.json'), stable({ baselineHash: hash(bytes), count: 0, hash: null }), { flag: 'wx' });
  return { session: id, sessionPath: directory, baseline: { head: who.head, base: resolvedBase, scope, documents: documents.filter(d => d.inScope).length }, readingEntries: baseline.readingEntries };
}
function inScopeForRequest(p, scope) { return p === scope || p.startsWith(`${scope}/`); }
function sessionDirectory(root, value) {
  if (!value) fail('--session is required.');
  const home = safePath(root, 'tmp/review-docs/sessions', { noLinks: true });
  const directory = path.isAbsolute(value) || value.includes('/') || value.includes('\\') ? path.resolve(root, value) : path.join(home, value);
  if (path.dirname(directory) !== home) fail('The session must be directly under tmp/review-docs/sessions in the current worktree.');
  safePath(root, path.relative(root, directory), { missing: false, noLinks: true });
  return directory;
}
export function loadSession(root, value) {
  const directory = sessionDirectory(root, value);
  for (const name of ['baseline.json', 'head.json', 'events.jsonl']) safePath(root, path.relative(root, path.join(directory, name)), { missing: false, noLinks: true });
  const bytes = fs.readFileSync(path.join(directory, 'baseline.json'));
  const baseline = JSON.parse(bytes), head = JSON.parse(fs.readFileSync(path.join(directory, 'head.json'), 'utf8'));
  if (baseline.schemaVersion !== 1 || head.baselineHash !== hash(bytes)) fail('The baseline integrity check failed.');
  const who = identity(root);
  for (const field of ['root', 'gitDir', 'commonDir']) if (who[field] !== baseline[field]) fail(`Session worktree identity mismatch: ${field}`);
  const raw = fs.readFileSync(path.join(directory, 'events.jsonl'), 'utf8');
  const events = raw.split('\n').filter(Boolean).map(line => JSON.parse(line));
  let previous = null;
  events.forEach((event, i) => {
    const { hash: eventHash, ...body } = event;
    if (event.seq !== i + 1 || event.previousHash !== previous || event.baselineHash !== head.baselineHash || eventHash !== hash(stable(body))) fail('Event history chain is corrupt.');
    previous = eventHash;
  });
  if (head.count !== events.length || head.hash !== previous) fail('Event history length or final hash mismatch.');
  return { directory, baseline, head, events };
}
// Lock the entire read, verify and append sequence to prevent lost updates.
export async function withLock(root, value, action) {
  const directory = sessionDirectory(root, value);
  const lockHome = safePath(root, 'tmp/review-docs/locks', { noLinks: true });
  fs.mkdirSync(lockHome, { recursive: true });
  const lock = path.join(lockHome, `${path.basename(directory)}.lock`);
  safePath(root, path.relative(root, lock), { noLinks: true });
  let descriptor;
  for (let i = 0; i < 100; i++) {
    try { descriptor = fs.openSync(lock, 'wx'); break; }
    catch (error) { if (error.code !== 'EEXIST') throw error; await new Promise(resolve => setTimeout(resolve, 25)); }
  }
  if (descriptor === undefined) fail('Another process holds the session lock. If it exited unexpectedly, verify that the lock is stale before removing .lock.');
  try { return await action(loadSession(root, value)); }
  finally { fs.closeSync(descriptor); fs.unlinkSync(lock); }
}
export function append(session, payload) {
  const body = { ...payload, id: crypto.randomUUID(), seq: session.head.count + 1, at: new Date().toISOString(), baselineHash: session.head.baselineHash, previousHash: session.head.hash };
  const event = { ...body, hash: hash(stable(body)) };
  const log = path.join(session.directory, 'events.jsonl'), head = path.join(session.directory, 'head.json');
  fs.writeFileSync(`${log}.next`, session.events.map(e => stable(e)).concat(stable(event)).join('\n') + '\n', { flag: 'wx' });
  fs.writeFileSync(`${head}.next`, stable({ baselineHash: session.head.baselineHash, count: event.seq, hash: event.hash }), { flag: 'wx' });
  fs.renameSync(`${log}.next`, log);
  fs.renameSync(`${head}.next`, head);
  return event;
}
export function dependenciesFor(root, baseline, scope, evidence = []) {
  const env = environment(root, baseline.scope);
  return { base: comparisonBase(root, baseline).current, tool: env.tool, rules: env.rules,
    membership: env.documents.map(d => d.path), files: Object.fromEntries([...new Set([...scope, ...evidence.map(e => e.path)])].sort().map(p => [p, readHash(root, p)])) };
}
export function currentEvent(root, session, event) {
  if (!event.dependencies) return true;
  if (comparisonBase(root, session.baseline).status !== 'current') return false;
  return stable(event.dependencies) === stable(dependenciesFor(root, session.baseline, event.scope || [], event.evidence || []));
}
export function comparisonBase(root, baseline) {
  const current = baseline.baseArgument ? git(root, ['rev-parse', '--verify', '--end-of-options', `${baseline.baseArgument}^{commit}`], true).trim() || null : baseline.base;
  return { frozen: baseline.base, argument: baseline.baseArgument, current, status: current === baseline.base ? 'current' : 'moved' };
}
export function sessionDocuments(root, baseline) {
  const current = inventory(root, baseline.scope), present = new Set(current.map(d => d.path));
  return [...current, ...baseline.documents.filter(d => !present.has(d.path)).map(d => ({ ...d, hash: null }))].sort((a, b) => a.path.localeCompare(b.path));
}
