import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { toolDirectory } from './dependencies.mjs';

export const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
export const stable = value => JSON.stringify(value);
export const unix = value => value.split(path.sep).join('/');
export function fail(message) { throw new Error(message); }
export function git(root, args, allowFailure = false) {
  try { return execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 128 * 1024 * 1024, windowsHide: true }); }
  catch (error) { if (allowFailure) return error.stdout || ''; throw new Error(`Git operation failed: ${error.stderr || error.message}`); }
}
export function identity(root) {
  root = fs.realpathSync(root);
  if (path.resolve(git(root, ['rev-parse', '--show-toplevel']).trim()).toLowerCase() !== root.toLowerCase()) fail('The workspace must be the root of a Git worktree.');
  const branch = git(root, ['symbolic-ref', '--quiet', '--short', 'HEAD'], true).trim() || null;
  const head = git(root, ['rev-parse', '--verify', '--quiet', 'HEAD^{commit}'], true).trim() || null;
  if (!head && !branch) fail('Cannot resolve Git HEAD.');
  return { root, branch, head, gitDir: fs.realpathSync(git(root, ['rev-parse', '--absolute-git-dir']).trim()),
    commonDir: fs.realpathSync(path.resolve(root, git(root, ['rev-parse', '--git-common-dir']).trim())) };
}
export function inside(root, target) {
  const relative = path.relative(root, target);
  return relative === '' || (!relative.startsWith(`..${path.sep}`) && relative !== '..' && !path.isAbsolute(relative));
}
// Check spelling and link targets component by component to keep paths inside the worktree.
export function safePath(root, relative, { missing = true, noLinks = false } = {}) {
  if (typeof relative !== 'string' || relative.includes('\0')) fail('Invalid path.');
  const absolute = path.resolve(root, relative);
  if (!inside(root, absolute)) fail(`Path escapes the worktree: ${relative}`);
  let current = root;
  for (const segment of path.relative(root, absolute).split(path.sep).filter(Boolean)) {
    if (!fs.existsSync(current)) break;
    const entries = fs.readdirSync(current);
    if (!entries.includes(segment)) {
      if (entries.some(entry => entry.toLowerCase() === segment.toLowerCase())) fail(`Path case mismatch: ${relative}`);
      if (!missing) fail(`Path does not exist: ${relative}`);
      current = path.join(current, segment); continue;
    }
    current = path.join(current, segment);
    if (fs.lstatSync(current).isSymbolicLink() && noLinks) fail(`Links are prohibited in session directories: ${relative}`);
    if (!inside(root, fs.realpathSync(current))) fail(`Symbolic link escapes the worktree: ${relative}`);
  }
  return absolute;
}
export function readHash(root, relative) {
  const file = safePath(root, relative);
  return fs.existsSync(file) && fs.statSync(file).isFile() ? hash(fs.readFileSync(file)) : null;
}
export function fileList(root) {
  return [...new Set(git(root, ['ls-files', '--cached', '--others', '--exclude-standard', '-z']).split('\0').filter(Boolean))]
    .filter(p => !/^(tmp|target|node_modules|\.git)\//.test(p) && !p.includes('/node_modules/')).sort();
}
export function isDocument(p) {
  if (p === 'tools/requirements-docs.txt') return false;
  return /\.(md|markdown|mdx|html?|svg|rst|adoc|txt|i18n\.yaml)$/i.test(p) || /(^|\/)(AGENTS|LICENSE[^/]*|COPYING[^/]*|NOTICE[^/]*|SOURCES[^/]*|sources\.json|licenses\.json)$/i.test(p);
}
export function rules() {
  const value = JSON.parse(fs.readFileSync(path.join(toolDirectory, 'rules.json'), 'utf8'));
  if (value.schemaVersion !== 1) fail('Unsupported rule version.');
  return value;
}
export function classify(p, r = rules()) {
  if (r.generatedEntries[p]) return { kind: 'generated', rule: `rules.json:generatedEntries:${p}`, ...r.generatedEntries[p], requiredReview: false, exclusionReason: 'Review generated files through their listed source owners. Routine documentation reviews exclude these outputs.' };
  if (r.generatedPaths.includes(p) || r.generatedPrefixes.some(prefix => p.startsWith(prefix)) || r.generatedSuffixes.some(suffix => p.endsWith(suffix))) return { kind: 'generated', rule: 'rules.json:generatedPaths/generatedPrefixes/generatedSuffixes', owner: r.generatedOwner, requiredReview: false, exclusionReason: 'Review generated files through their maintenance entry points. Routine documentation reviews exclude these outputs.' };
  const basename = path.posix.basename(p);
  if (r.licenseEntries[p] || new RegExp(r.licenseBasenamePattern, 'i').test(basename) || new RegExp(r.licenseDirectoryPattern, 'i').test(p)) return { kind: 'protected_source_or_license', rule: r.licenseEntries[p] ? `rules.json:licenseEntries:${p}` : 'rules.json:licenseBasenamePattern/licenseDirectoryPattern', ...r.licenseEntries[p], automaticProseEdits: false, requiredReview: false, exclusionReason: 'Preserve original license and third-party license text. Verify linked targets when needed.' };
  if (r.protectedBasenames.some(n => n.toLowerCase() === basename.toLowerCase()) || new RegExp(r.protectedSourceBasenamePattern, 'i').test(basename)) return { kind: 'protected_source_or_license', rule: 'rules.json:protectedBasenames/protectedSourceBasenamePattern', automaticProseEdits: false };
  if (/\.(md|markdown)$/i.test(p)) return { kind: 'handwritten', rule: 'Markdown candidate; content ownership still requires review' };
  return { kind: 'unclassified', rule: 'No explicit source rule; extension does not establish generated status' };
}
export function inScope(p, scope) { return scope.length === 0 || scope.some(s => p === s || p.startsWith(`${s}/`)); }
export function inventory(root, scope) {
  const r = rules();
  return fileList(root).filter(isDocument).map(p => {
    const classification = classify(p, r), selected = inScope(p, scope);
    return { path: p, hash: classification.requiredReview === false ? null : readHash(root, p), ...classification, selected, inScope: selected && classification.requiredReview !== false };
  });
}
export function entries(root, documents) {
  const all = new Set(fileList(root));
  const result = new Set(rules().readingEntries.flatMap(p => [p, p.replace(/\.md$/, '.zh.md')]).filter(p => all.has(p)));
  for (const doc of documents) {
    let dir = path.posix.dirname(doc.path);
    while (dir !== '.') {
      for (const name of ['AGENTS.md', 'AGENTS.zh.md']) {
        const candidate = path.posix.join(dir, name);
        if (all.has(candidate)) result.add(candidate);
      }
      dir = path.posix.dirname(dir);
    }
  }
  return [...result].sort();
}
export function toolHashes() {
  const values = Object.fromEntries(fs.readdirSync(toolDirectory).filter(p => /\.(mjs|json)$/.test(p)).sort().map(p => [`.agents/skills/review-docs/scripts/${p}`, hash(fs.readFileSync(path.join(toolDirectory, p)))]));
  values['.agents/skills/review-docs/scripts/check-docs.ps1'] = hash(fs.readFileSync(path.join(toolDirectory, 'check-docs.ps1')));
  return values;
}
export function environment(root, scope) {
  const docs = inventory(root, scope);
  const entryPaths = entries(root, docs.filter(d => d.inScope));
  const r = rules();
  const classificationEvidence = [...new Set([r.generatedOwner, ...Object.values(r.generatedEntries).map(e => e.owner),
    ...Object.values(r.generatedEntries).map(e => e.evidence.split(':')[0]), ...Object.values(r.licenseEntries).map(e => e.evidence.split(':')[0])])].sort();
  return { documents: docs.filter(d => d.inScope).map(d => ({ path: d.path, hash: d.hash })),
    rules: Object.fromEntries([...new Set([...entryPaths, ...classificationEvidence])].sort().map(p => [p, readHash(root, p)])), tool: toolHashes() };
}
export function status(root) {
  return { porcelain: git(root, ['status', '--porcelain=v1', '-z', '--untracked-files=all']),
    staged: git(root, ['diff', '--cached', '--binary', '--no-ext-diff']), unstaged: git(root, ['diff', '--binary', '--no-ext-diff']) };
}
