import { AstBuilder, GherkinClassicTokenMatcher, Parser, compile } from '@cucumber/gherkin';
import mermaid from 'mermaid';
import { readFileSync, writeFileSync, statSync, readdirSync, realpathSync } from 'node:fs';
import { resolve, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';

const here = fileURLToPath(new URL('.', import.meta.url));
const root = resolve(here, '../..');
const read = path => readFileSync(resolve(here, path), 'utf8').replaceAll('\r\n', '\n');
const begin = '<!-- journey:start -->';
const end = '<!-- journey:end -->';

function checkedPath(base, name) {
  assert.match(name, /^[a-zA-Z0-9_./-]+$/);
  const path = realpathSync(resolve(base, name));
  assert.ok(path.startsWith(root + sep) && statSync(path).isFile(), 'Invalid file: ' + name);
  return relative(here, path).split(sep).join('/');
}

function indexExamples(feature, source) {
  let id = 0;
  const next = () => String(++id);
  const doc = new Parser(new AstBuilder(next), new GherkinClassicTokenMatcher()).parse(source);
  const rows = new Map();
  for (const rule of doc.feature.children) {
    for (const {scenario} of rule.rule?.children ?? [rule]) {
      for (const examples of scenario?.examples ?? []) {
        for (const row of examples.tableBody) rows.set(row.id, row.cells[0].value);
      }
    }
  }
  const cases = new Map();
  for (const item of compile(doc, feature, next)) {
    assert.equal(item.tags.length, 1, 'Give each scenario one stable tag: ' + item.name);
    const row = rows.get(item.astNodeIds.at(-1));
    const key = item.tags[0].name.slice(1) + (row === undefined ? '' : ':' + row);
    assert.ok(!cases.has(key), 'Duplicate example: ' + key);
    cases.set(key, item);
  }
  return cases;
}

const captures = JSON.parse(read('captures.json'));

function evidenceLink(node) {
  // Version 1's two-element Dart tuple remains supported.
  assert.equal(Number(!!node.test) + Number(!!node.evidence), 1, 'Expected one evidence reference');
  const {kind, path: file, anchor} = node.evidence ??
    {kind: 'dart', path: node.test[0], anchor: node.test[1]};
  if (kind === 'gap') {
    assert.ok(node.limit?.trim(), 'Explain the coverage gap');
    return 'Unverified';
  }
  const path = checkedPath(root, file);
  const text = read(path);
  assert.ok(typeof anchor === 'string' && anchor.trim() && !/[\r\n]/.test(anchor), 'Invalid anchor');
  const types = {
    dart: ['_test.dart', 'Flutter', /\b(?:testWidgets|test)\(\s*$/],
    kotlin: ['.kt', 'Kotlin', /@Test\s+(?:public\s+)?fun\s+$/],
    rust: ['.rs', 'Rust', /#\[test\]\s+(?:async\s+)?fn\s+$/],
    python: ['.py', 'Python', /(?:^|\n)\s*(?:async\s+)?def\s+$/],
    source: ['', 'Source', /$/],
  };
  assert.ok(Object.hasOwn(types, kind), 'Unknown evidence kind: ' + kind);
  const [extension, label, before] = types[kind];
  assert.ok(file.endsWith(extension), 'Wrong evidence type: ' + file);
  if (kind === 'source') assert.ok(node.limit?.trim(), 'State the limits of source evidence');
  if (kind === 'python') assert.match(anchor, /^test/);
  const marker = kind === 'dart' ? "'" + anchor + "'" : kind === 'source' ? anchor : anchor + '(';
  const matches = [];
  for (let i = text.indexOf(marker); i >= 0; i = text.indexOf(marker, i + marker.length)) {
    if (before.test(text.slice(0, i)) && (kind !== 'dart' || /^\s*,/.test(text.slice(i + marker.length)))) matches.push(i);
  }
  assert.equal(matches.length, 1, 'Missing or ambiguous test: ' + anchor);
  return '[' + label + '](' + path + '#L' + text.slice(0, matches[0]).split('\n').length + ')';
}

function captureLink(capture) {
  if (!capture) return '—';
  const path = checkedPath(here, capture.path);
  assert.match(path, /\.png$/);
  const digest = createHash('sha256').update(readFileSync(resolve(here, path))).digest('hex');
  const record = captures[path];
  assert.ok(record && record.sha256 === digest && record.kind === capture.kind,
    'Capture provenance mismatch: ' + path);
  const proof = checkedPath(root, record.source);
  return '[' + record.kind + '](' + path + ') [origin](' + proof + ')';
}

export function build(model, feature, source) {
  assert.equal(model.version, 1, 'Unsupported journey version');
  assert.match(model.component, /^[A-Z][a-zA-Z0-9]*$/);
  const cases = indexExamples(feature, source);
  const used = new Set();
  const nodes = new Map();
  const stories = new Set();
  const graph = ['flowchart TD'];
  const table = ['| Step | Widgetbook | Acceptance example | Evidence | Capture |',
                 '| --- | --- | --- | --- | --- |'];
  const dart = ['// Generated from docs/journeys/' + model.component.toLowerCase() + '.json. Do not edit.',
    "part of '" + model.component.toLowerCase() + "_preview.dart';", '',
    "const " + model.component.toLowerCase() + "Component = '" + model.component + "';", '',
    'enum ' + model.component + 'Scenario {'];
  for (const node of model.nodes) {
    const {id, label, story, example, capture, limit} = node;
    assert.match(id, /^[a-z][A-Za-z0-9]*$/);
    assert.match(label, /^[\p{L}\d ,?()-]+$/u);
    assert.ok(!nodes.has(id), 'Duplicate step: ' + id);
    nodes.set(id, label);
    graph.push('  step_' + id + '["' + label + '"]');
    let catalog = '—';
    if (story !== undefined) {
      assert.match(story, /^[\p{L}\d ,?()-]+$/u);
      assert.ok(!stories.has(story), 'Duplicate story: ' + story);
      stories.add(story);
      dart.push('  ' + id + "('" + story + "'),");
      catalog = '[' + story + '](../../apps/widgetbook/lib/' +
        model.component.toLowerCase() + '.g.dart#L' + dart.length + ')';
    }
    const item = cases.get(example);
    assert.ok(item, 'Unknown example: ' + example);
    assert.ok(!used.has(example), 'Unmapped or repeated example: ' + example);
    used.add(example);
    const testLink = evidenceLink(node) + (limit ? ' — ' + limit : '');
    const image = captureLink(capture);
    table.push('| ' + [label, catalog, '[' + item.name + '](' + feature + '#L' +
      item.location.line + ')', testLink, image].join(' | ') + ' |');
  }
  if (model.external === true) assert.equal(stories.size, 0, 'External journey cannot generate stories');
  else assert.ok(stories.size, 'No Widgetbook stories');
  assert.deepEqual(used, new Set(cases.keys()), 'Unmapped Gherkin example');
  assert.ok(nodes.has(model.start), 'Unknown start');
  const reachable = new Set([model.start]);
  for (const [from, action, to] of model.edges) {
    assert.ok(nodes.has(from) && nodes.has(to), 'Unknown transition: ' + from + ' -> ' + to);
    assert.match(action, /^[\p{L}\d ,?-]+$/u);
    graph.push('  step_' + from + ' -->|' + action + '| step_' + to);
  }
  for (const id of reachable) {
    for (const [from, , to] of model.edges) if (from === id) reachable.add(to);
  }
  assert.equal(reachable.size, nodes.size, 'Unreachable journey step');
  dart[dart.length - 1] = dart.at(-1).replace(/,$/, ';');
  dart.push('', '  const ' + model.component + 'Scenario(this.title);', '', '  final String title;', '}', '');
  return { graph: graph.join('\n'), dart: stories.size ? dart.join('\n') : null, table: table.join('\n') };
}

export function update(path, expected, check) {
  if (check) assert.ok(read(path) === expected, 'Stale ' + path + '. Run npm run generate in docs/journeys.');
  else writeFileSync(resolve(here, path), expected);
}

async function generate(name, check) {
  const model = JSON.parse(read(name + '.json'));
  assert.equal(model.component.toLowerCase(), name);
  assert.match(model.surface, /^[^|\r\n]+$/);
  const feature = name + '.feature';
  const { graph, dart, table } = build(model, feature, read(feature));
  await mermaid.parse(graph);
  const guide = read(name + '.md');
  assert.equal(guide.split(begin).length, 2, 'Expected one journey:start marker');
  assert.equal(guide.split(end).length, 2, 'Expected one journey:end marker');
  assert.ok(guide.indexOf(begin) < guide.indexOf(end));
  // Check local references in hand-written instructions as well as generated rows.
  const narrative = guide.slice(0, guide.indexOf(begin)) + guide.slice(guide.indexOf(end));
  for (const [, link] of narrative.matchAll(/\]\(([^)#\s]+)/g)) {
    if (!link.startsWith('https://')) checkedPath(here, link);
  }
  const section = [begin, '## Journey through ' + (model.title ?? model.component),
    '```mermaid\n' + graph + '\n```',
    !dart ? 'Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.' :
    'Open **Journeys → ' + model.component + '** in [Widgetbook](../../apps/widgetbook/README.md). ' +
    'Story links show the generated Dart entries. A dash means no standalone story or capture. ' +
    'Device captures come from instrumented builds. Test links identify checks, not run results.',
    table, '[Journey source](' + name + '.json) · [How to update](README.md)', end].join('\n\n');
  update(name + '.md', guide.slice(0, guide.indexOf(begin)) + section +
    guide.slice(guide.indexOf(end) + end.length), check);
  if (dart) update('../../apps/widgetbook/lib/' + name + '.g.dart', dart, check);
  return '| [' + (model.title ?? model.component) + '](' + name + '.md) | ' + model.surface +
    ' | ' + model.nodes.length + ' | ' + (dart ? 'Widgetbook' : 'Guide') + ' |';
}

export function discover(files) {
  const names = new Set();
  for (const file of files) {
    if (['README.md', 'package.json', 'package-lock.json', 'captures.json'].includes(file)) continue;
    if (!/\.(json|feature|md)$/.test(file)) continue;
    const name = file.split('.')[0];
    assert.match(name, /^[a-z][a-z0-9]*$/);
    names.add(name);
  }
  for (const name of names) {
    for (const ext of ['json','feature','md']) {
      assert.ok(files.includes(name + '.' + ext), 'Incomplete journey: ' + name);
    }
  }
  return [...names].sort();
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const check = process.argv.includes('--check');
  const index = ['<!-- catalog:start -->', '| Journey | Surface | Steps | Preview |',
    '| --- | --- | ---: | --- |'];
  for (const name of discover(readdirSync(here))) index.push(await generate(name, check));
  index.push('<!-- catalog:end -->');
  const guide = read('README.md');
  const block = /<!-- catalog:start -->[\s\S]*?<!-- catalog:end -->/g;
  assert.equal(guide.match(block)?.length, 1, 'Expected one catalog block');
  update('README.md', guide.replace(block, () => index.join('\n')), check);
}
