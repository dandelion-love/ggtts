import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { build, update, discover } from './generate.mjs';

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

test('discover complete journeys in stable order', () => {
  const files = ['system', 'reader'].flatMap(n => [n+'.feature', n+'.md', n+'.json']);
  assert.deepEqual(discover([...files, 'captures.json', 'README.md']), ['reader', 'system']);
  for (const file of files) assert.throws(() => discover(files.filter(f => f !== file)), /Incomplete/);
});

test('external journeys need no Dart output and cannot advertise a preview', () => {
  assert.throws(() => render(m => m.external = true), /External journey/);
  const view = render(m => {
    m.external = true;
    for (const n of m.nodes) delete n.story;
  });
  assert.equal(view.dart, null);
});

test('only named declarations count as test evidence', () => {
  function check(evidence, limit) {
    return render(m => {
      delete m.nodes[0].test;
      Object.assign(m.nodes[0], {evidence, limit});
    });
  }
  for (const [kind,path,anchor] of [
    ['kotlin','android/system/src/test/kotlin/ggtts/system/HostAppTest.kt','aSystemReadIsRefusedWhileTheAppReads'],
    ['rust','crates/ggtts-cli/tests/stream_cli.rs','stream_flags_are_checked'],
    ['python','scripts/test_feedback_page.py','test_round_trip_and_supplementary_cjk'],
  ]) {
    assert.ok(check({kind,path,anchor}).table.includes(path + '#L'));
    assert.throws(() => check({kind,path,anchor:anchor+'Old'}), /Missing or ambiguous/);
  }
  assert.throws(() => check({kind:'gap'}), /coverage gap/);
  assert.throws(() => check({kind:'source',path:'README.md',anchor:'x'}), /limits/);
  assert.throws(() => check({kind:'rust',path:'crates/ggtts-cli/tests/stream_cli.rs',anchor:'scratch'}), /Missing/);
  assert.ok(check({kind:'gap'}, 'Manual check pending').table.includes('Unverified'));
});
