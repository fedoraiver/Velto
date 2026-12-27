import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { dependencies, defaultWorkspace, toolDirectory } from './dependencies.mjs';
import { git, hash, safePath, inventory } from './workspace.mjs';
import { init, loadSession, withLock, append } from './session.mjs';
import { check } from './check.mjs';
import { record } from './records.mjs';
import { report } from './report.mjs';
import localized from './fixtures.zh-CN.json' with { type: 'json' };

const deps = await dependencies();
const home = path.join(defaultWorkspace, 'tmp/review-docs/test-fixtures');
fs.mkdirSync(home, { recursive: true });
let counter = 0;
function trustFixture(root) {
  // Trust only the temporary repositories created by this test process.
  const index = Number(process.env.GIT_CONFIG_COUNT || 0);
  process.env[`GIT_CONFIG_KEY_${index}`] = 'safe.directory';
  process.env[`GIT_CONFIG_VALUE_${index}`] = root.replaceAll('\\', '/');
  process.env.GIT_CONFIG_COUNT = String(index + 1);
}
function write(root, name, content) { fs.mkdirSync(path.dirname(path.join(root, name)), { recursive: true }); fs.writeFileSync(path.join(root, name), content); }
function commit(root, message = 'fixture') { git(root, ['add', '.']); git(root, ['-c', 'user.name=Review Docs Tests', '-c', 'user.email=review-docs@example.invalid', 'commit', '--allow-empty', '-m', message]); }
function fixture(files = { 'README.md': '# Document\n', 'AGENTS.md': '# Rules\n' }) {
  const root = path.join(home, `${localized.directory}-${process.pid}-${counter++}`);
  fs.mkdirSync(root, { recursive: true });
  trustFixture(root);
  git(root, ['init', '-q']);
  write(root, '.gitignore', 'tmp/\n');
  for (const [name, content] of Object.entries(files)) write(root, name, content);
  commit(root);
  return root;
}
function start(root, scope = [], base) { const result = init(root, scope, base); return loadSession(root, result.session); }
function evidence(p = 'README.md') { return [{ path: p, reference: 'Simulated evidence for tests only. No actual reading took place.'  }]; }
async function add(root, session, input) { return withLock(root, session.baseline.id, s => record(root, s, { schemaVersion: 1, ...input })); }
function assignment(actor, role = 'reviewer', scope = ['README.md']) { return { type: 'assignment', actor, role, scope, evidence: evidence(), execution: { model: 'gpt-6.3-astra', effort: 'medium', forkTurns: 'none' } }; }
function review(actor, type = 'content_review', scope = ['README.md']) { return { type, actor, scope, evidence: evidence(), result: 'no_findings', findings: [] }; }
function cli(args, cwd = defaultWorkspace) {
  return new Promise(resolve => {
    const child = spawn(process.execPath, [path.join(toolDirectory, 'cli.mjs'), ...args], { cwd, windowsHide: true });
    let out = '', err = ''; child.stdout.on('data', x => out += x); child.stderr.on('data', x => err += x);
    child.on('close', code => resolve({ code, out, err, json: JSON.parse(out) }));
  });
}

test('A worktree can be frozen before the first commit but an explicit base must resolve to a commit', async () => {
  const root = fs.mkdtempSync(path.join(home, 'unborn-'));
  trustFixture(root);
  git(root, ['init', '-q']);
  write(root, '.gitignore', 'tmp/\n');
  write(root, 'README.md', '# Velto\n');
  assert.throws(() => start(root, [], 'HEAD'), /Git/);
  const session = start(root);
  assert.equal(session.baseline.head, null);
  assert.equal(session.baseline.base, null);
  assert.equal(Buffer.from(session.baseline.snapshots['README.md'], 'base64').toString(), '# Velto\n');
  await withLock(root, session.baseline.id, async s => append(s, { type: 'mechanical', result: await check(root, s.baseline, deps) }));
  assert.equal(report(root, loadSession(root, session.baseline.id)).mechanical.status, 'pass');
  write(root, 'README.md', '# Changed\n');
  assert.equal(report(root, loadSession(root, session.baseline.id)).mechanical.status, 'stale');
});

test('The baseline preserves pre-existing staged, unstaged, untracked, deleted and renamed paths across appends', async () => {
  const root = fixture({ 'README.md': '# Before\n', 'delete.md': '# Delete\n', 'old.md': '# Rename\n' });
  write(root, 'README.md', '# Staged\n'); git(root, ['add', 'README.md']); write(root, 'README.md', '# Unstaged\n');
  fs.unlinkSync(path.join(root, 'delete.md')); git(root, ['mv', 'old.md', 'renamed.md']); write(root, 'new.md', '# New\n');
  const session = start(root), before = fs.readFileSync(path.join(session.directory, 'baseline.json'));
  assert.match(session.baseline.initialStatus.porcelain, /MM README.md/);
  assert.match(session.baseline.initialStatus.porcelain, / D delete.md/);
  assert.match(session.baseline.initialStatus.porcelain, /R  renamed.md\0old.md/);
  assert.match(session.baseline.initialStatus.porcelain, /\?\? new.md/);
  assert.equal(session.baseline.documents.find(d => d.path === 'delete.md').hash, null);
  await add(root, session, assignment('reviewer'));
  assert.deepEqual(fs.readFileSync(path.join(session.directory, 'baseline.json')), before);
  write(root, 'README.md', '# Round change\n');
  assert.equal(report(root, loadSession(root, session.baseline.id)).changesSinceInit.find(d => d.path === 'README.md').before, hash('# Unstaged\n'));
});

test('Markdown AST handles GFM slugs, Chinese paths, parentheses, percent encoding, reference images and HTML while ignoring code', async () => {
  const root = fixture(localized.markdown);
  write(root, 'image.png', 'not decoded');
  const result = await check(root, start(root).baseline, deps);
  assert.deepEqual(result.problems, []);
  assert.equal(result.status, 'pass');
});

test('Report broken links, case mismatches, escaping paths, affected incoming links and external protocols separately', async () => {
  const root = fixture({ 'README.md': '# Main\n[external](https://example.invalid)\n[vs](vscode://file/a)\n[case](Target.md)\n[out](../../outside.md)\n', 'target.md': '# New\n', 'outside.md': '[incoming](target.md#old)\n' });
  const all = await check(root, start(root).baseline, deps);
  assert.equal(all.externalLinks.length, 2);
  assert.equal(all.status, 'fail');
  assert.ok(all.problems.some(p => /case mismatch/.test(p.message)));
  assert.ok(all.problems.some(p => /escapes/.test(p.message)));
  const scoped = await check(root, start(root, ['target.md']).baseline, deps);
  assert.ok(scoped.problems.some(p => p.path === 'outside.md' && p.outsideScope && p.code === 'missing_anchor'));
});

test('Check skill frontmatter, unfinished templates and whitespace in diffs', async () => {
  const root = fixture({ 'README.md': '# A\n', 'a/SKILL.md': '---\nname: a\ndescription: TODO\n---\n# TODO\n' });
  write(root, 'README.md', '# A  \n');
  const result = await check(root, start(root).baseline, deps);
  assert.ok(result.problems.some(p => p.code === 'skill_field'));
  assert.ok(result.problems.some(p => p.code === 'skill_skeleton'));
  assert.ok(result.problems.some(p => p.code === 'diff_whitespace'));
});

test('Keep unknown HTML and SVG, protect licenses and sources, and omit ignored additions', () => {
  const root = fixture({ 'README.md': '# A\n', 'unknown.svg': '<svg/>', 'LICENSE.md': 'License', 'assets/sources.json': '{}' });
  write(root, '.gitignore', 'tmp/\nignored.md\n'); write(root, 'ignored.md', '# Ignore\n'); write(root, '.hidden/guide.md', '# Hidden\n');
  const docs = inventory(root, []);
  assert.equal(docs.find(d => d.path === 'unknown.svg').kind, 'unclassified');
  assert.equal(docs.find(d => d.path === 'LICENSE.md').kind, 'protected_source_or_license');
  assert.equal(docs.find(d => d.path === 'assets/sources.json').automaticProseEdits, false);
  assert.ok(docs.some(d => d.path === '.hidden/guide.md'));
  assert.ok(!docs.some(d => d.path === 'ignored.md'));
});

test('Enforce a single editor, actual dispatch metadata and reviewer independence', async () => {
  const root = fixture(), session = start(root);
  await add(root, session, assignment('writer', 'editor'));
  await assert.rejects(add(root, session, assignment('other', 'editor')), /one editor/);
  await assert.rejects(add(root, session, assignment('writer', 'independent_reviewer')), /previous editor/);
  const actual = assignment('bad').execution;
  await assert.rejects(add(root, session, { ...assignment('bad'), execution: { ...actual, availableModels: ['other'] } }), /declared capabilities/);
  await assert.rejects(add(root, session, { ...assignment('bad'), execution: { ...actual, forkTurns: 'all' } }), /forkTurns/);
  await assert.rejects(add(root, session, { ...assignment('bad'), execution: { ...actual, requestedModel: 'other' } }), /does not match/);
  await assert.rejects(add(root, session, { ...assignment('bad'), execution: { ...actual, requestedEffort: 'high' } }), /does not match/);
  await assert.rejects(add(root, session, { ...review('reviewer'), findings: undefined }), /findings/);
  write(root, 'README.md', '# Changed\n');
  await assert.rejects(add(root, session, assignment('writer', 'independent_reviewer')), /previous editor/);
});

test('All roles use gpt-6.3-astra with task-specific effort regardless of declared capabilities', async () => {
  const root = fixture(), session = start(root);
  for (const [role, effort] of [['editor', 'low'], ['reviewer', 'medium'], ['links', 'high'], ['independent_reviewer', 'xhigh']]) {
    const input = assignment(role, role);
    input.execution.effort = effort;
    for (const type of ['assignment', 'delegation']) {
      const wrong = { ...input.execution, model: 'other', availableModels: ['other'] };
      await assert.rejects(add(root, session, { ...input, type, execution: wrong }), /gpt-6\.3-astra/);
      const badEffort = { ...input.execution, effort: 'invalid', availableEfforts: ['invalid'] };
      await assert.rejects(add(root, session, { ...input, type, execution: badEffort }), /reasoning effort/);
      const event = await add(root, session, { ...input, type });
      assert.equal(event.execution.model, 'gpt-6.3-astra');
      assert.equal(event.execution.effort, effort);
    }
  }
});

test('Link checks and outstanding delegations cannot replace named content and independent reviews', async () => {
  const root = fixture(), session = start(root, ['README.md']);
  await withLock(root, session.baseline.id, async s => append(s, { type: 'mechanical', result: await check(root, s.baseline, deps) }));
  let result = report(root, loadSession(root, session.baseline.id));
  assert.equal(result.coverage[0].status, 'links_only'); assert.equal(result.complete, false);
  await add(root, session, { ...assignment('reader'), type: 'delegation' });
  await add(root, session, review('reader'));
  assert.equal(report(root, loadSession(root, session.baseline.id)).coverage[0].status, 'delegated_pending');
  await add(root, session, review('reader', 'return'));
  await add(root, session, assignment('final', 'independent_reviewer'));
  await add(root, session, review('final', 'independent_review'));
  result = report(root, loadSession(root, session.baseline.id));
  assert.equal(result.complete, true); assert.equal(result.content.status, 'no_findings');
});

test('Evidence changes invalidate reviews and reconfirmation preserves history while commits alone do not invalidate evidence', async () => {
  const root = fixture(), session = start(root, ['README.md']);
  await add(root, session, assignment('reader')); const event = await add(root, session, review('reader'));
  await withLock(root, session.baseline.id, async s => append(s, { type: 'mechanical', result: await check(root, s.baseline, deps) }));
  commit(root, 'pure commit');
  assert.equal(report(root, loadSession(root, session.baseline.id)).mechanical.status, 'pass');
  write(root, 'README.md', '# Changed\n');
  assert.equal(report(root, loadSession(root, session.baseline.id)).mechanical.status, 'stale');
  assert.equal(report(root, loadSession(root, session.baseline.id)).coverage[0].status, 'pending');
  await add(root, session, { type: 'reconfirmation', actor: 'reader', scope: ['README.md'], evidence: evidence(), eventId: event.id, reason: 'Reviewed the required facts again after changes.' });
  const loaded = loadSession(root, session.baseline.id);
  assert.equal(loaded.events.find(e => e.id === event.id).evidence[0].hash, event.evidence[0].hash);
  assert.equal(report(root, loaded).coverage[0].status, 'content_reviewed');
});

test('Changes to referenced rules invalidate mechanical and review evidence in a scoped session', async () => {
  const references = ['scope', 'delegation', 'review-rules', 'validation']
    .map(name => `.agents/skills/review-docs/references/${name}.md`);
  for (const changed of references) {
    const files = { 'README.md': '# Main\n', 'AGENTS.md': '# Rules\n' };
    for (const reference of references) files[reference] = `# ${reference}\n`;
    const root = fixture(files), session = start(root, ['README.md']);
    for (const reference of references) {
      assert.ok(session.baseline.readingEntries.includes(reference));
      assert.equal(session.baseline.environment.rules[reference], hash(files[reference]));
    }
    await add(root, session, assignment('reader'));
    await add(root, session, review('reader'));
    await add(root, session, assignment('final', 'independent_reviewer'));
    await add(root, session, review('final', 'independent_review'));
    await withLock(root, session.baseline.id, async s => append(s, { type: 'mechanical', result: await check(root, s.baseline, deps) }));
    let result = report(root, loadSession(root, session.baseline.id));
    assert.equal(result.mechanical.status, 'pass');
    assert.equal(result.complete, true);
    // Appending events must not invalidate earlier evidence.
    await add(root, session, review('reader'));
    result = report(root, loadSession(root, session.baseline.id));
    assert.equal(result.mechanical.status, 'pass');
    assert.equal(result.complete, true);
    write(root, changed, `${files[changed]}Changed\n`);
    result = report(root, loadSession(root, session.baseline.id));
    assert.equal(result.mechanical.status, 'stale');
    assert.equal(result.coverage[0].status, 'pending');
    assert.equal(result.coverage[0].independentReview, false);
    assert.deepEqual(result.coverage[0].independentEvents, []);
    assert.equal(result.complete, false);
  }
});

test('Changed inputs prevent a passing check and linked source files count as dependencies', async () => {
  const root = fixture({ 'README.md': '# A\n[source](code.rs)\n', 'code.rs': 'fn main() {}\n' });
  const session = start(root, ['README.md']);
  const result = await check(root, session.baseline, deps, { afterRead: () => write(root, 'code.rs', 'changed') });
  assert.equal(result.status, 'fail');
  assert.ok(result.problems.some(p => p.code === 'input_changed_during_check'));
});

test('Concurrent appends preserve all events and history tampering or truncation is rejected', async () => {
  const root = fixture(), session = start(root);
  await Promise.all(Array.from({ length: 8 }, (_, i) => add(root, session, assignment(`reader${i}`))));
  assert.equal(loadSession(root, session.baseline.id).events.length, 8);
  const log = path.join(session.directory, 'events.jsonl'), original = fs.readFileSync(log, 'utf8');
  fs.writeFileSync(log, original.replace('reader0', 'tampered'));
  assert.throws(() => loadSession(root, session.baseline.id), /Event history/);
  fs.writeFileSync(log, original.split('\n').slice(0, -2).join('\n') + '\n');
  assert.throws(() => loadSession(root, session.baseline.id), /Event history/);
});

test('Reject tampered baselines and sessions outside the worktree', () => {
  const root = fixture(), session = start(root);
  assert.throws(() => loadSession(root, '../escape'), /session must/);
  const base = path.join(session.directory, 'baseline.json'); fs.appendFileSync(base, ' ');
  assert.throws(() => loadSession(root, session.baseline.id), /baseline integrity/);
});

test('Reject junction or symlink escapes and explicitly skip on unsupported file systems', t => {
  const root = fixture(), outside = fixture();
  try { fs.symlinkSync(outside, path.join(root, 'escape'), process.platform === 'win32' ? 'junction' : 'dir'); }
  catch (error) {
    if (['EISDIR', 'ENOTSUP', 'EPERM', 'EINVAL', 'EACCES'].includes(error.code)) { t.skip(`The file system cannot create a junction or symlink (${error.code}). This case remains unverified.`); return; }
    throw error;
  }
  assert.throws(() => safePath(root, 'escape/README.md'), /escapes/);
});

test('The latest named result supersedes earlier unverified findings and resolved constraints do not block completion', async () => {
  const root = fixture(), session = start(root, ['README.md']);
  await add(root, session, assignment('reader'));
  await add(root, session, { ...review('reader'), result: 'unverified' });
  await add(root, session, review('reader'));
  await add(root, session, assignment('final', 'independent_reviewer'));
  await add(root, session, { ...review('final', 'independent_review'), result: 'findings', findings: [{ severity: 'constraint', message: 'Required facts are missing.' }] });
  await withLock(root, session.baseline.id, async s => append(s, { type: 'mechanical', result: await check(root, s.baseline, deps) }));
  assert.equal(report(root, loadSession(root, session.baseline.id)).complete, false);
  await add(root, session, review('final', 'independent_review'));
  assert.equal(report(root, loadSession(root, session.baseline.id)).complete, true);
});

test('Preserve deletion and coverage for documents untracked at session start', () => {
  const root = fixture(); write(root, 'draft.md', '# Draft\n'); const session = start(root);
  fs.unlinkSync(path.join(root, 'draft.md'));
  const result = report(root, session);
  assert.equal(result.changesSinceInit.find(d => d.path === 'draft.md').after, null);
  assert.ok(result.coverage.some(d => d.path === 'draft.md'));
});

test('Reject missing and empty scopes and retain only exclusions for four thousand generated files', async () => {
  const root = fixture({ 'README.md': '# Main\n', 'SOURCES.md': '# Sources\n[source](README.md)\n', 'ATTRIBUTION.md': '# Attribution\n', 'LICENSE.md': 'Pure license\n' });
  assert.throws(() => start(root, ['docs/typo-does-not-exist.md']), /scope does not exist/);
  for (let i = 0; i < 4000; i++) write(root, `docs/generated/page-${i}.i18n.yaml`, '/example:\n');
  const session = start(root), generated = session.baseline.documents.filter(d => d.kind === 'generated');
  assert.equal(generated.length, 4000);
  assert.ok(generated.every(d => !d.inScope && d.hash === null));
  assert.equal(Object.keys(session.baseline.snapshots).length, 3);
  assert.ok(session.baseline.documents.find(d => d.path === 'SOURCES.md').inScope);
  assert.ok(session.baseline.documents.find(d => d.path === 'ATTRIBUTION.md').inScope);
  const result = await check(root, session.baseline, deps);
  assert.equal(result.status, 'pass');
  assert.ok(!Object.keys(result.readInputs).some(p => p.endsWith('.i18n.yaml')));
  assert.equal(report(root, session).exclusions.length, 4001);
  assert.throws(() => start(root, ['docs/generated']), /scope contains no/);
});

test('Exclude bilingual records, licenses and dependency manifests while retaining unknown HTML', async () => {
  const root = fixture({ 'README.md': '# Main\n', 'README.i18n.yaml': '/main:\n',
    'tools/requirements-docs.txt': 'markdown-it-py', 'assets/example.html': '<div id="example">unknown origin</div>',
    'assets/LICENSE.txt': 'License' });
  const session = start(root);
  const generated = session.baseline.documents.find(d => d.path === 'README.i18n.yaml');
  assert.equal(generated.kind, 'generated'); assert.equal(generated.owner, 'tools/doc_sync.py');
  assert.equal(session.baseline.documents.find(d => d.path === 'assets/example.html').kind, 'unclassified');
  assert.equal(session.baseline.documents.filter(d => d.requiredReview === false).length, 2);
  const result = await check(root, session.baseline, deps);
  assert.equal(result.status, 'pass'); assert.equal(result.discoveredDocuments, 4); assert.equal(result.parsedDocuments, 2);
  assert.equal(result.checkedDocuments, 2); assert.equal(result.scannedDocuments, 2);
});

test('CLI accepts spaces and Chinese paths in linked worktrees from another directory and read-only checks leave sessions unchanged', async () => {
  const original = fixture(), linked = `${original}-linked`;
  trustFixture(linked);
  git(original, ['worktree', 'add', '-q', '-b', 'test-linked', linked]);
  const created = await cli(['init', '--workspace', linked, '--scope', path.relative(home, path.join(linked, 'README.md'))], home);
  assert.equal(created.code, 0);
  const session = loadSession(linked, created.json.session);
  assert.notEqual(session.baseline.gitDir, session.baseline.commonDir);
  const before = Object.fromEntries(fs.readdirSync(session.directory).map(name => [name, hash(fs.readFileSync(path.join(session.directory, name)))]));
  assert.equal((await cli(['check', '--workspace', linked, '--session', session.baseline.id], home)).code, 0);
  const after = Object.fromEntries(fs.readdirSync(session.directory).map(name => [name, hash(fs.readFileSync(path.join(session.directory, name)))]));
  assert.deepEqual(after, before);
  assert.equal((await cli(['report', '--workspace', linked, '--session', session.baseline.id, '--require-complete'], home)).code, 1);
  assert.equal((await cli(['report', '--workspace', original, '--session', session.directory], home)).code, 2);
});

test('A changed base requires a new session without reusing events and unknown options exit with code 2', async () => {
  const root = fixture(), first = start(root, ['README.md']);
  write(root, 'README.md', '# B\n'); commit(root, 'next');
  const next = start(root, ['README.md']);
  assert.notEqual(first.baseline.base, next.baseline.base);
  assert.equal(next.events.length, 0);
  assert.equal((await cli(['report', '--workspace', root, '--session', first.baseline.id, '--base', 'HEAD'])).code, 2);
});

test('Advancing an explicit base invalidates checks and reviews while a frozen default HEAD permits empty commits', async () => {
  const root = fixture(); git(root, ['branch', 'comparison-base']);
  const session = start(root, ['README.md'], 'comparison-base');
  await add(root, session, assignment('reader')); await add(root, session, review('reader'));
  await withLock(root, session.baseline.id, async s => append(s, { type: 'mechanical', result: await check(root, s.baseline, deps) }));
  commit(root, 'pure commit'); git(root, ['branch', '-f', 'comparison-base', 'HEAD']);
  const result = report(root, loadSession(root, session.baseline.id));
  assert.equal(result.mechanical.status, 'stale');
  assert.equal(result.coverage[0].status, 'pending');
  assert.equal(result.comparisonBase.status, 'moved');
  await assert.rejects(add(root, session, review('reader')), /comparison base moved/);
  assert.ok((await check(root, session.baseline, deps)).problems.some(p => p.code === 'base_moved'));
});

test('Markdown and HTML diagnostics after frontmatter retain source line numbers', async () => {
  const root = fixture({ 'README.md': '# Main\n', 's/SKILL.md': '---\nname: s\ndescription: valid\n---\n\n# Title\n\n[link](missing.md)\n\n<a href="other-missing.md">bad</a>\n' });
  const result = await check(root, start(root).baseline, deps);
  assert.equal(result.problems.find(p => p.url === 'missing.md').line, 8);
  assert.equal(result.problems.find(p => p.url === 'other-missing.md').line, 10);
});

test('Returned link delegations do not count as content reviews', async () => {
  const root = fixture(), session = start(root, ['README.md']);
  await add(root, session, { ...assignment('links', 'links'), type: 'delegation' });
  await add(root, session, review('links', 'return'));
  assert.equal(report(root, loadSession(root, session.baseline.id)).coverage[0].status, 'pending');
});

test('Independent review returns provide role-specific coverage and cannot bypass editor independence', async () => {
  const root = fixture(), session = start(root, ['README.md']);
  await add(root, session, { ...assignment('reviewer'), type: 'delegation' });
  await add(root, session, review('reviewer', 'return'));
  await add(root, session, { ...assignment('final', 'independent_reviewer'), type: 'delegation' });
  await add(root, session, review('final', 'return'));
  await withLock(root, session.baseline.id, async s => append(s, { type: 'mechanical', result: await check(root, s.baseline, deps) }));
  assert.equal(report(root, loadSession(root, session.baseline.id)).complete, true);
  await assert.rejects(add(root, session, assignment('final', 'editor')), /independent reviewer/);
  await add(root, session, { ...assignment('conflict', 'independent_reviewer'), type: 'delegation' });
  await add(root, session, assignment('conflict', 'editor'));
  await assert.rejects(add(root, session, review('conflict', 'return')), /previously edited/);
});

test('Manual exclusions require subsequent independent confirmation by someone other than the decision maker', async () => {
  const root = fixture(), session = start(root, ['README.md']);
  await add(root, session, assignment('decider', 'independent_reviewer'));
  await add(root, session, review('decider', 'independent_review'));
  await add(root, session, assignment('final', 'independent_reviewer'));
  await add(root, session, review('final', 'independent_review'));
  await add(root, session, { type: 'exclusion', actor: 'decider', scope: ['README.md'], evidence: evidence(), reason: 'Explicitly outside this content review.' });
  await withLock(root, session.baseline.id, async s => append(s, { type: 'mechanical', result: await check(root, s.baseline, deps) }));
  assert.equal(report(root, loadSession(root, session.baseline.id)).complete, false);
  await add(root, session, review('decider', 'independent_review'));
  assert.equal(report(root, loadSession(root, session.baseline.id)).complete, false);
  await add(root, session, review('final', 'independent_review'));
  assert.equal(report(root, loadSession(root, session.baseline.id)).complete, true);
});

test('Unverified findings block strict completion until a named resolution while suggestions do not block it', async () => {
  const root = fixture(), session = start(root, ['README.md']);
  await add(root, session, assignment('reader'));
  await add(root, session, { ...review('reader'), result: 'findings', findings: [{ severity: 'unverified', message: 'Local facts still require verification.' }] });
  await add(root, session, assignment('final', 'independent_reviewer'));
  await add(root, session, review('final', 'independent_review'));
  await withLock(root, session.baseline.id, async s => append(s, { type: 'mechanical', result: await check(root, s.baseline, deps) }));
  let result = report(root, loadSession(root, session.baseline.id));
  assert.equal(result.complete, false); assert.equal(result.content.status, 'unverified'); assert.equal(result.unresolvedUnverified.length, 1);
  await add(root, session, { ...review('reader'), result: 'findings', findings: [{ severity: 'unverified', message: 'The listed evidence confirms the local facts.', resolved: true }] });
  assert.equal(report(root, loadSession(root, session.baseline.id)).complete, true);
  await add(root, session, { ...review('reader'), result: 'findings', findings: [{ severity: 'suggestion', message: 'Optional wording improvement.' }] });
  assert.equal(report(root, loadSession(root, session.baseline.id)).complete, true);
});

test('PowerShell restores the working directory and npm cache when invoked from elsewhere', () => {
  const root = fixture();
  const script = path.join(defaultWorkspace, '.agents/skills/review-docs/scripts/check-docs.ps1');
  const quote = value => `'${value.replaceAll("'", "''")}'`;
  const code = `$env:npm_config_cache='original-cache'; $before=(Get-Location).Path; & ${quote(script)} init --workspace ${quote(root)} --scope ${quote(path.join(root, 'README.md'))}; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; if ((Get-Location).Path -ne $before -or $env:npm_config_cache -ne 'original-cache') { exit 9 }`;
  const output = execFileSync('pwsh', ['-NoProfile', '-Command', code], { cwd: home, encoding: 'utf8', windowsHide: true });
  assert.equal(JSON.parse(output).command, 'init');
});

test('PowerShell restores the environment and emits a single error JSON for old Node, missing arguments or missing dependencies', () => {
  const root = fixture(), script = path.join(defaultWorkspace, '.agents/skills/review-docs/scripts/check-docs.ps1');
  const quote = value => `'${value.replaceAll("'", "''")}'`;
  const probe = (target, args, prefix = '') => {
    const code = `$env:npm_config_cache='original-cache'; $before=(Get-Location).Path; $encodingBefore=[Console]::OutputEncoding.WebName; $pipelineBefore=$OutputEncoding.WebName; ${prefix}; $payload = & ${quote(target)} ${args}; $code = $LASTEXITCODE; @{payload=($payload -join [Environment]::NewLine); code=$code; sameLocation=((Get-Location).Path -eq $before); sameCache=($env:npm_config_cache -eq 'original-cache'); sameEncoding=([Console]::OutputEncoding.WebName -eq $encodingBefore -and $OutputEncoding.WebName -eq $pipelineBefore)} | ConvertTo-Json -Compress -EscapeHandling EscapeNonAscii`;
    return JSON.parse(execFileSync('pwsh', ['-NoProfile', '-Command', code], { cwd: root, encoding: 'utf8', windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] }));
  };
  const checkError = result => {
    assert.equal(result.code, 2); assert.equal(result.sameLocation, true); assert.equal(result.sameCache, true); assert.equal(result.sameEncoding, true);
    const json = JSON.parse(result.payload); assert.equal(json.schemaVersion, 1); assert.equal(typeof json.error, 'string'); return json;
  };
  checkError(probe(script, ''));
  if (process.platform === 'win32') {
    write(root, 'fake-node/node.cmd', '@echo off\r\necho 20.0.0\r\nexit /b 0\r\n');
    const json = checkError(probe(script, 'init', `$env:PATH=${quote(path.join(root, 'fake-node'))}+[IO.Path]::PathSeparator+$env:PATH`));
    assert.match(json.error, /22\.13/);
    const environment = { ...process.env }, pathKey = Object.keys(environment).find(key => key.toLowerCase() === 'path');
    environment[pathKey] = path.join(root, 'fake-node') + path.delimiter + environment[pathKey];
    const direct = spawnSync('pwsh', ['-NoProfile', '-File', script, 'init'], { env: environment, cwd: root, encoding: 'utf8', windowsHide: true });
    assert.equal(direct.status, 2); assert.ok(!direct.stdout.includes('\uFFFD')); assert.ok(!direct.stderr.includes('\uFFFD'));
    assert.match(JSON.parse(direct.stdout).error, /requires Node.js/); assert.match(direct.stderr, /requires Node.js/);
  }
  for (const name of fs.readdirSync(toolDirectory).filter(p => /\.(mjs|json)$/.test(p))) write(root, `.agents/skills/review-docs/scripts/${name}`, fs.readFileSync(path.join(toolDirectory, name)));
  write(root, '.agents/skills/review-docs/scripts/check-docs.ps1', fs.readFileSync(script));
  const missing = checkError(probe(path.join(root, '.agents/skills/review-docs/scripts/check-docs.ps1'), 'init'));
  assert.match(missing.error, /Missing dependencies|lockfile/);
});

const skillScripts = '.agents/skills/review-docs/scripts';
function copyTool(root) {
  for (const name of fs.readdirSync(toolDirectory).filter(p => /\.(mjs|json|ps1)$/.test(p))) {
    write(root, `${skillScripts}/${name}`, fs.readFileSync(path.join(toolDirectory, name)));
  }
}
function copyRuntime(root) {
  // Tests reuse the installed runtime without fetching packages.
  fs.cpSync(path.join(defaultWorkspace, 'tmp/review-docs/runtime'), path.join(root, 'tmp/review-docs/runtime'), { recursive: true });
  // Match the fixture's exact manifest bytes after Git line ending conversion.
  for (const name of ['package.json', 'package-lock.json']) {
    fs.copyFileSync(path.join(root, skillScripts, name), path.join(root, 'tmp/review-docs/runtime', name));
  }
}
const psQuote = value => `'${value.replaceAll("'", "''")}'`;
function powershellProbe(script, args, cwd, prefix = '') {
  const code = `$env:npm_config_cache='original-cache'; $before=(Get-Location).Path; $encodingBefore=[Console]::OutputEncoding.CodePage; $pipelineBefore=$OutputEncoding.CodePage; ${prefix}; $payload = & ${psQuote(script)} ${args}; $code = $LASTEXITCODE; @{payload=($payload -join [Environment]::NewLine); code=$code; sameLocation=((Get-Location).Path -eq $before); sameCache=($env:npm_config_cache -eq 'original-cache'); sameEncoding=([Console]::OutputEncoding.CodePage -eq $encodingBefore -and $OutputEncoding.CodePage -eq $pipelineBefore)} | ConvertTo-Json -Compress -EscapeHandling EscapeNonAscii`;
  return JSON.parse(execFileSync('pwsh', ['-NoProfile', '-Command', code], { cwd, encoding: 'utf8', windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] }));
}
function restored(result, code) {
  assert.equal(result.code, code); assert.equal(result.sameLocation, true);
  assert.equal(result.sameCache, true); assert.equal(result.sameEncoding, true);
}

test('The relocated tool resolves its own linked worktree with spaces and Chinese characters and honors explicit workspace overrides', () => {
  const original = fixture(); copyTool(original); commit(original, 'Simulate relocated tool layout');
  const linked = `${original}-${localized.layout} linked`; trustFixture(linked);
  git(original, ['worktree', 'add', '-q', '-b', 'test-relocated', linked]);
  copyRuntime(linked);
  const target = path.join(linked, skillScripts);
  const direct = spawnSync(process.execPath, [path.join(target, 'cli.mjs'), 'init', '--scope', path.join(linked, 'README.md')], { cwd: original, encoding: 'utf8', windowsHide: true });
  assert.equal(direct.status, 0, direct.stderr);
  const created = JSON.parse(direct.stdout), session = loadSession(linked, created.session);
  assert.equal(session.baseline.root, fs.realpathSync(linked));
  assert.notEqual(session.baseline.gitDir, session.baseline.commonDir);
  assert.equal(path.dirname(created.sessionPath), path.join(linked, 'tmp/review-docs/sessions'));
  const ps = powershellProbe(path.join(target, 'check-docs.ps1'), 'init', original);
  restored(ps, 0); assert.equal(loadSession(linked, JSON.parse(ps.payload).session).baseline.root, fs.realpathSync(linked));
  const explicit = powershellProbe(path.join(target, 'check-docs.ps1'), `init --workspace ${psQuote(original)}`, home);
  restored(explicit, 0); assert.equal(loadSession(original, JSON.parse(explicit.payload).session).baseline.root, fs.realpathSync(original));
  assert.equal(fs.existsSync(path.join(linked, 'tools/review-docs')), false);
  assert.equal(fs.existsSync(path.join(linked, 'scripts/check-docs.ps1')), false);
});

test('Missing dependencies cannot be borrowed from the caller worktree and no installation, cache or session is created by default', () => {
  const root = fixture(); copyTool(root);
  // Matching manifests alone must not allow borrowing another worktree's modules.
  for (const name of ['package.json', 'package-lock.json']) write(root, `tmp/review-docs/runtime/${name}`, fs.readFileSync(path.join(toolDirectory, name)));
  const script = path.join(root, skillScripts, 'check-docs.ps1');
  const result = powershellProbe(script, 'init --scope README.md', defaultWorkspace);
  restored(result, 2);
  const error = JSON.parse(result.payload);
  assert.match(error.error, /Missing dependencies or lockfile mismatch/);
  assert.ok(error.error.includes(`${skillScripts}/check-docs.ps1 -InstallDependencies`));
  const direct = spawnSync(process.execPath, [path.join(root, skillScripts, 'cli.mjs'), 'init', '--workspace', defaultWorkspace, '--scope', 'docs/guide.md'], { cwd: defaultWorkspace, encoding: 'utf8', windowsHide: true });
  assert.equal(direct.status, 2); assert.match(JSON.parse(direct.stdout).error, /Missing dependencies or lockfile mismatch/);
  assert.equal(fs.existsSync(path.join(root, 'tmp/review-docs/sessions')), false);
  assert.equal(fs.existsSync(path.join(root, 'tmp/review-docs/npm-cache')), false);
});

test('Explicit installation confines manifests and npm context to this worktree and restores the environment after success or failure', () => {
  for (const npmCode of [0, 1]) {
    const root = fixture(); copyTool(root);
    const probePath = path.join(root, 'tmp/review-docs/npm-probe.json');
    const prefix = `function npm { [IO.File]::WriteAllText(${psQuote(probePath)}, (@{cwd=(Get-Location).Path; cache=$env:npm_config_cache; arguments=@($args)} | ConvertTo-Json -Compress)); $global:LASTEXITCODE=${npmCode} }`;
    const result = powershellProbe(path.join(root, skillScripts, 'check-docs.ps1'), '-InstallDependencies', home, prefix);
    restored(result, npmCode ? 2 : 0);
    const invocation = JSON.parse(fs.readFileSync(probePath, 'utf8'));
    assert.equal(invocation.cwd, path.join(root, 'tmp/review-docs/runtime'));
    assert.equal(invocation.cache, path.join(root, 'tmp/review-docs/npm-cache'));
    assert.deepEqual(invocation.arguments, ['ci', '--ignore-scripts', '--no-audit', '--no-fund']);
    for (const name of ['package.json', 'package-lock.json']) assert.deepEqual(fs.readFileSync(path.join(root, 'tmp/review-docs/runtime', name)), fs.readFileSync(path.join(toolDirectory, name)));
    if (npmCode) assert.match(JSON.parse(result.payload).error, /Dependency installation failed/);
    assert.equal(fs.existsSync(path.join(root, 'tmp/review-docs/sessions')), false);
  }
});

test('Entry point and module changes invalidate recorded checks while read-only reports preserve history', () => {
  const root = fixture(); copyTool(root); copyRuntime(root); commit(root, 'Simulate tool layout');
  const target = path.join(root, skillScripts);
  const invoke = args => {
    const result = spawnSync(process.execPath, [path.join(target, 'cli.mjs'), ...args], { cwd: home, encoding: 'utf8', windowsHide: true });
    assert.equal(result.status, 0, result.stderr); return JSON.parse(result.stdout);
  };
  const created = invoke(['init', '--scope', path.join(root, 'README.md')]);
  invoke(['check', '--session', created.session, '--record']);
  assert.equal(invoke(['report', '--session', created.session]).mechanical.status, 'pass');
  const snapshot = () => Object.fromEntries(['baseline.json', 'events.jsonl', 'head.json'].map(name => [name, hash(fs.readFileSync(path.join(created.sessionPath, name)))]));
  const before = snapshot();
  fs.appendFileSync(path.join(target, 'check-docs.ps1'), '\n# Simulate a launcher change\n');
  assert.equal(invoke(['report', '--session', created.session]).mechanical.status, 'stale');
  assert.deepEqual(snapshot(), before);
  invoke(['check', '--session', created.session, '--record']);
  assert.equal(invoke(['report', '--session', created.session]).mechanical.status, 'pass');
  const moduleBefore = snapshot();
  fs.appendFileSync(path.join(target, 'markdown.mjs'), '\n// Simulate a module change\n');
  assert.equal(invoke(['report', '--session', created.session]).mechanical.status, 'stale');
  assert.deepEqual(snapshot(), moduleBefore);
});
