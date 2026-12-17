import { AstBuilder, GherkinClassicTokenMatcher, Parser, compile } from '@cucumber/gherkin';
import mermaid from 'mermaid';
import { readFileSync, writeFileSync, statSync } from 'node:fs';
import { resolve, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const here = fileURLToPath(new URL('.', import.meta.url));
const root = resolve(here, '../..');
const read = path => readFileSync(resolve(here, path), 'utf8').replaceAll('\r\n', '\n');
const begin = '<!-- journey:start -->';
const end = '<!-- journey:end -->';

function checkedPath(base, name) {
  assert.match(name, /^[a-zA-Z0-9_./-]+$/);
  const path = resolve(base, name);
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

export function build(model, feature, source) {
  assert.equal(model.version, 1, 'Unsupported journey version');
  assert.match(model.component, /^[A-Z][a-zA-Z0-9]*$/);
  const cases = indexExamples(feature, source);
  const used = new Set();
  const nodes = new Map();
  const stories = new Set();
  const graph = ['flowchart TD'];
  const table = ['| Step | Widgetbook | Acceptance example | Test | Capture |',
                 '| --- | --- | --- | --- | --- |'];
  const dart = ['// Generated from docs/journeys/' + model.component.toLowerCase() + '.json. Do not edit.',
    "part of '" + model.component.toLowerCase() + "_preview.dart';", '',
    "const " + model.component.toLowerCase() + "Component = '" + model.component + "';", '',
    'enum ' + model.component + 'Scenario {'];
  for (const {id, label, story, example, test, capture, limit} of model.nodes) {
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
    used.add(example);
    const [file, title] = test;
    assert.ok(file.endsWith('_test.dart') && title.length > 0, 'Expected a named Flutter test');
    const path = checkedPath(root, file);
    const text = read(path);
    const marker = "'" + title + "'";
    const offset = text.indexOf(marker);
    assert.ok(offset >= 0 && offset === text.lastIndexOf(marker) &&
      /\b(?:testWidgets|test)\(\s*$/.test(text.slice(0, offset)), 'Missing or ambiguous test: ' + title);
    const testLink = '[Flutter](' + path + '#L' + text.slice(0, offset).split('\n').length +
      ')' + (limit ? ' — ' + limit : '');
    let image = '—';
    if (capture) {
      const src = checkedPath(here, capture.path);
      assert.match(src, /\.png$/);
      assert.equal(capture.kind, src.startsWith('../android/data/') ? 'Tab S9' : 'Simulation',
        'Capture provenance mismatch');
      image = '[' + capture.kind + '](' + src + ')';
    }
    table.push('| ' + [label, catalog, '[' + item.name + '](' + feature + '#L' +
      item.location.line + ')', testLink, image].join(' | ') + ' |');
  }
  assert.ok(stories.size, 'No Widgetbook stories');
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
  return { graph: graph.join('\n'), dart: dart.join('\n'), table: table.join('\n') };
}

export function update(path, expected, check) {
  if (check) assert.ok(read(path) === expected, 'Stale ' + path + '. Run npm run generate in docs/journeys.');
  else writeFileSync(resolve(here, path), expected);
}

async function generate(name, check) {
  const model = JSON.parse(read(name + '.json'));
  assert.equal(model.component.toLowerCase(), name);
  const feature = name + '.feature';
  const { graph, dart, table } = build(model, feature, read(feature));
  await mermaid.parse(graph);
  const guide = read(name + '.md');
  assert.equal(guide.split(begin).length, 2, 'Expected one journey:start marker');
  assert.equal(guide.split(end).length, 2, 'Expected one journey:end marker');
  assert.ok(guide.indexOf(begin) < guide.indexOf(end));
  const section = [begin, '## Journey through ' + model.component,
    '```mermaid\n' + graph + '\n```',
    'Open **Journeys → ' + model.component + '** in [Widgetbook](../../apps/widgetbook/README.md). ' +
    'Story links show the generated Dart entries. A dash means no standalone story or capture. ' +
    'Device captures come from instrumented builds. Test links identify checks, not run results.',
    table, '[Journey source](' + name + '.json) · [How to update](README.md)', end].join('\n\n');
  update(name + '.md', guide.slice(0, guide.indexOf(begin)) + section +
    guide.slice(guide.indexOf(end) + end.length), check);
  update('../../apps/widgetbook/lib/' + name + '.g.dart', dart, check);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  for (const name of ['reader']) await generate(name, process.argv.includes('--check'));
}
