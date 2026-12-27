import path from 'node:path';
import { readHash, safePath, fail, inScope, unix, stable } from './workspace.mjs';
import { append, dependenciesFor, currentEvent, sessionDocuments, comparisonBase } from './session.mjs';

const types = ['assignment', 'content_review', 'independent_review', 'exclusion', 'delegation', 'return', 'reconfirmation'];
const roles = ['editor', 'reviewer', 'independent_reviewer', 'links'];
const reviewModel = 'gpt-6.3-astra';
const efforts = ['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'];
const reviewTypes = ['content_review', 'independent_review', 'return'];
function nonempty(value, field) { if (typeof value !== 'string' || !value.trim()) fail(`${field} must be a nonempty string.`); }
function overlap(a, b) { return a.some(x => b.some(y => x === y || x.startsWith(`${y}/`) || y.startsWith(`${x}/`))); }
export function record(root, session, input) {
  if (comparisonBase(root, session.baseline).status !== 'current') fail('The explicit comparison base moved. Start a new session without reusing previous review records.');
  if (input.schemaVersion !== 1 || !types.includes(input.type)) fail('Invalid record schemaVersion or type.');
  nonempty(input.actor, 'actor');
  if (!Array.isArray(input.scope) || !input.scope.length) fail('The scope must be a nonempty array of files.');
  input.scope = [...new Set(input.scope)];
  const documents = sessionDocuments(root, session.baseline).filter(d => d.inScope);
  for (const p of input.scope) {
    safePath(root, p);
    if (!documents.some(d => d.path === p) || !inScope(p, session.baseline.scope)) fail(`Specify an individual document within the session scope: ${p}`);
  }
  if (!Array.isArray(input.evidence) || !input.evidence.length) fail('Evidence must include files and references.');
  const evidence = input.evidence.map(item => {
    nonempty(item.path, 'evidence.path'); nonempty(item.reference, 'evidence.reference');
    const relative = unix(path.relative(root, safePath(root, item.path)));
    if (/^(tmp|target|node_modules)\//.test(relative)) fail('Temporary sessions and caches cannot serve as content evidence.');
    const digest = readHash(root, relative);
    if (digest === null) fail(`Evidence file does not exist: ${item.path}`);
    if (item.hash !== undefined && item.hash !== digest) fail(`Evidence hash changed: ${item.path}`);
    return { path: relative, hash: digest, reference: item.reference };
  });
  if (['assignment', 'delegation'].includes(input.type)) {
    if (!roles.includes(input.role)) fail('Invalid assignment or delegation role.');
    const execution = input.execution;
    if (!execution || execution.forkTurns !== 'none') fail('Execution must declare the actual model and effort with forkTurns set to none.');
    // Declared capabilities can narrow the allowed choices but cannot override the review policy.
    if (execution.model !== reviewModel) fail(`review-docs subagents must use ${reviewModel}`);
    if (!efforts.includes(execution.effort)) fail('Unsupported reasoning effort.');
    for (const [key, value] of [['availableModels', execution.model], ['availableEfforts', execution.effort]]) {
      const available = execution[key];
      if (available !== undefined && (!Array.isArray(available) || !available.includes(value))) fail('The actual model or effort falls outside the declared capabilities.');
    }
    for (const [requested, actual] of [['requestedModel', 'model'], ['requestedEffort', 'effort']]) if (execution[requested] && execution[requested] !== execution[actual]) fail(`${requested} does not match the actual call parameters.`);
    if (input.role === 'editor') {
      const conflict = session.events.find(e => ['assignment', 'delegation'].includes(e.type) && e.role === 'editor' && e.actor !== input.actor && overlap(e.scope, input.scope));
      if (conflict) fail(`Only one editor may own a file. Existing editor: ${conflict.actor}`);
    }
    if (input.role === 'independent_reviewer' && session.events.some(e => ['assignment', 'delegation'].includes(e.type) && e.role === 'editor' && e.actor === input.actor)) fail('A previous editor cannot act as the independent reviewer.');
    if (input.role === 'editor' && session.events.some(e => (e.type === 'independent_review' || (e.type === 'return' && e.role === 'independent_reviewer')) && e.actor === input.actor)) fail('A previous independent reviewer cannot register as an editor.');
  }
  if (reviewTypes.includes(input.type)) {
    if (!['no_findings', 'findings', 'unverified'].includes(input.result)) fail('Invalid content review result.');
    if (!Array.isArray(input.findings)) fail('A content review requires a findings array.');
    if (input.result === 'findings' && !input.findings.length) fail('A findings result requires specific findings.');
    if (input.result === 'no_findings' && input.findings.length) fail('A no_findings result requires an empty findings array.');
    for (const finding of input.findings) {
      if (!['constraint', 'suggestion', 'unverified'].includes(finding.severity)) fail('Invalid finding severity.');
      nonempty(finding.message, 'finding.message');
      if (finding.resolved !== undefined && typeof finding.resolved !== 'boolean') fail('finding.resolved must be a boolean.');
    }
    const returnedDelegation = input.type === 'return' ? session.events.findLast(e => e.type === 'delegation' && e.actor === input.actor && input.scope.every(p => e.scope.includes(p))) : null;
    if (input.type === 'return' && !returnedDelegation) fail('No matching delegation for this return.');
    const role = input.type === 'return' ? returnedDelegation.role : input.type === 'independent_review' ? 'independent_reviewer' : 'reviewer';
    const assignment = session.events.find(e => ['assignment', 'delegation'].includes(e.type) && e.actor === input.actor && e.role === role && input.scope.every(p => e.scope.includes(p)));
    if (!assignment) fail(`Missing ${role} assignment or delegation for this review.`);
    if ((input.type === 'independent_review' || (input.type === 'return' && role === 'independent_reviewer')) && session.events.some(e => ['assignment', 'delegation'].includes(e.type) && e.role === 'editor' && e.actor === input.actor)) fail('The independent reviewer previously edited this scope.');
    if (input.type === 'return') input.role = role;
  }
  if (input.type === 'exclusion') nonempty(input.reason, 'reason');
  if (input.type === 'reconfirmation') {
    nonempty(input.reason, 'reason'); nonempty(input.eventId, 'eventId');
    const target = session.events.find(e => e.id === input.eventId);
    if (!target || !reviewTypes.includes(target.type) || target.actor !== input.actor || !target.scope.every(p => input.scope.includes(p))) fail('The original reviewer must reconfirm the complete scope of the original event under their own name.');
  }
  const payload = { schemaVersion: 1, type: input.type, actor: input.actor, scope: input.scope, evidence };
  for (const field of ['role', 'execution', 'result', 'findings', 'reason', 'eventId']) if (input[field] !== undefined) payload[field] = input[field];
  // Assignments persist across edits. Review evidence is bound to the files actually reviewed.
  if (!['assignment', 'delegation'].includes(input.type)) {
    payload.dependencies = dependenciesFor(root, session.baseline, input.scope, evidence);
    if (evidence.some(item => payload.dependencies.files[item.path] !== item.hash) || stable(payload.dependencies) !== stable(dependenciesFor(root, session.baseline, input.scope, evidence))) fail('Evidence inputs changed during record. Cannot combine evidence from different versions.');
  }
  return append(session, payload);
}
export function effectiveReviews(root, session) {
  const reconfirmations = session.events.filter(e => e.type === 'reconfirmation' && currentEvent(root, session, e));
  return session.events.filter(e => reviewTypes.includes(e.type) && (currentEvent(root, session, e) || reconfirmations.some(r => r.eventId === e.id)));
}
