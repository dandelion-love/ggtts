import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/render_queue.dart';
import 'package:ggtts_app/saved_reads.dart';

void main() {
  late Directory root;
  late File file;
  setUp(() {
    root = Directory.systemTemp.createTempSync('ggtts-render-queue-');
    file = File('${root.path}${Platform.pathSeparator}render-queue.json');
  });
  tearDown(() => root.deleteSync(recursive: true));

  RenderLater passage(String text, {String model = 'one'}) => RenderLater(
    id: RenderQueue.newId(),
    text: text,
    model: model,
    render: const {
      'render': {'seed': 7},
    },
    speaker: 'a',
    send: 'yue',
    shown: 'yue',
  );

  Future<RenderQueue> reopened() async {
    final queue = RenderQueue(file);
    await queue.load();
    return queue;
  }

  test('the queue survives the app, in order and whole', () async {
    final queue = RenderQueue(file);
    await queue.load();
    expect(queue.passages, isEmpty);
    await Future.wait([
      for (final text in ['one', 'two', 'three']) queue.add(passage(text)),
    ]);
    await queue.fail(queue.passages[1].id, 'Read failed.');
    await queue.remove(queue.passages[0].id);
    final again = await reopened();
    expect(again.passages.map((p) => (p.text, p.error)), [
      ('two', 'Read failed.'),
      ('three', null),
    ]);
    final three = again.passages.last;
    expect(three.render, {
      'render': {'seed': 7},
    });
    expect((three.speaker, three.send, three.shown), ('a', 'yue', 'yue'));
    expect(again.waiting.map((p) => p.text), ['three']);
    await again.retry();
    expect(again.waiting, hasLength(2));
  });

  test('two reader screens share the queue and lose nothing', () async {
    final one = RenderQueue(file), two = RenderQueue(file);
    await Future.wait([one.load(), two.load()]);
    await Future.wait([
      for (var i = 0; i < 10; i++) ...[
        one.add(passage('one $i')),
        two.add(passage('two $i')),
      ],
    ]);
    await one.load();
    expect(one.passages, hasLength(20));
    await one.remove(one.passages.first.id);
    await two.fail(two.passages.last.id, 'Read failed.');
    expect(two.passages, hasLength(19));
    expect((await reopened()).waiting, hasLength(18));
    expect(File('${file.path}.lock').existsSync(), isFalse);
  });

  test('the lock of a killed app is taken over', () async {
    File('${file.path}.lock')
      ..createSync()
      ..setLastModifiedSync(DateTime.now().subtract(const Duration(hours: 1)));
    final queue = RenderQueue(file);
    await queue.add(passage('after'));
    expect((await reopened()).passages, hasLength(1));
  });

  test('a passage waits for the model it was added with', () async {
    final queue = RenderQueue(file);
    await queue.add(passage('other', model: 'two'));
    await queue.add(passage('mine'));
    expect(queue.next('one')?.text, 'mine');
    expect(queue.next('three'), isNull);
  });

  test('a file that cannot be read is put aside', () async {
    file.writeAsStringSync('{"version": 1, "passages": [{"id": 3}]}');
    final queue = await reopened();
    expect(queue.passages, isEmpty);
    expect(File('${file.path}.unreadable').existsSync(), isTrue);
    await queue.add(passage('new'));
    expect((await reopened()).passages, hasLength(1));
  });

  test('a read made before the app was killed is not made again', () async {
    final library = SavedReads(root);
    Future<String> made(RenderLater p) async {
      final pending = await library.begin(
        text: p.text,
        options: {renderLaterOption: p.id},
      );
      pending.append(Pcm(Float32List.fromList([0.25, -0.5]), 24000));
      return pending.finish();
    }

    final queue = RenderQueue(file);
    final saved = passage('saved'),
        complete = passage('complete'),
        waiting = passage('waiting');
    for (final p in [saved, complete, waiting]) {
      await queue.add(p);
    }
    await library.publish(await made(saved));
    await made(complete);
    expect(await queue.settle(saved, library), isTrue);
    expect(await queue.settle(complete, library), isTrue);
    expect(await queue.settle(waiting, library), isFalse);
    expect(queue.passages.map((p) => p.text), ['waiting']);
    expect((await library.list()).map((r) => r.text), {'saved', 'complete'});
    expect(await library.completedPending(), isEmpty);
  });
}
