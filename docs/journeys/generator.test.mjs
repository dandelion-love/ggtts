import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { build, update } from './generate.mjs';

const read = file => readFileSync(new URL(file, import.meta.url), 'utf8');
const source = read('reader.feature');
function render(change = () => {}, text = source) {
  const model = JSON.parse(read('reader.json'));
  change(model);
  return build(model, 'reader.feature', text);
}

test('both modes reach the player and select distinct outline rows', () => {
  const { graph, dart, table } = render();
  for (const mode of ['Speak', 'Render']) {
    assert.ok(graph.includes('step_completed' + mode + ' -->|Play| step_play'));
    const row = source.split('\n').findIndex(line => line.trim().startsWith('| ' + mode + ' '));
    assert.ok(row > 0);
    assert.ok(table.includes('Review a phrase after ' + mode + '](reader.feature#L' + (row + 1) + ')'));
    assert.ok(dart.includes('completed' + mode + "('Completed " + mode + "')"));
  }
});

test('reject missing, orphan and duplicate scenario IDs', () => {
  assert.throws(() => render(m => m.nodes[0].example = 'typo'), /Unknown example/);
  assert.throws(() => render(m => m.nodes[0].example = 'live'), /Unmapped/);
  assert.throws(() => render(undefined, source.replace('@choose', '@live')), /Duplicate example/);
});

test('reject disconnected steps, broken edges and duplicate catalog entries', () => {
  assert.throws(() => render(m => m.edges.push(['input','Go','missing'])), /Unknown transition/);
  assert.throws(() => render(m => m.edges = m.edges.filter(e => e[2] !== 'speak')), /Unreachable/);
  assert.throws(() => render(m => m.nodes[1].story = m.nodes[0].story), /Duplicate story/);
});

test('reject stale tests, missing screenshots and mislabeled simulations', () => {
  assert.throws(() => render(m => m.nodes[0].test[1] = 'old test'), /Missing or ambiguous/);
  assert.throws(() => render(m => m.nodes[1].capture.path = 'missing.png'), /ENOENT/);
  assert.throws(() => render(m => m.nodes[1].capture.kind = 'Tab S9'), /provenance/);
});

test('check mode detects drift without overwriting either output', () => {
  for (const path of ['reader.md', '../../apps/widgetbook/lib/reader.g.dart']) {
    const before = read(path);
    assert.throws(() => update(path, 'stale', true), /Stale/);
    assert.equal(read(path), before);
  }
});
