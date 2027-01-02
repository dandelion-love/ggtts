import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/read_feedback.dart';
import 'package:ggtts_app/read_files.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:ggtts_app/saved_reads_page.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const host = MethodChannel('ggtts/shared_feedback');
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  late Directory root;
  late SavedReads library;
  setUp(() {
    root = Directory.systemTemp.createTempSync('ggtts-read-feedback-');
    library = SavedReads(root);
  });
  tearDown(() {
    messenger.setMockMethodCallHandler(host, null);
    root.deleteSync(recursive: true);
  });

  Future<SavedRead> saved(String text) async {
    final pending = await library.begin(text: text, options: {});
    pending.append(Pcm(Float32List.fromList([0.25, -0.5, 0.125]), 24000));
    return library.publish(pending.finish());
  }

  /// The page's answer to [call], with the second Chinese character marked.
  String answer(MethodCall call, {String? digest}) {
    final arguments = call.arguments as Map;
    final input = jsonDecode(arguments['input'] as String) as Map;
    return jsonEncode({
      'format': 'ggtts-feedback-result/1',
      'id': input['id'],
      'input_sha256': digest ?? arguments['digest'],
      'items': [
        {
          'id': 'clip',
          'marks': [1],
          'rating': 'reject',
          'note': 'wrong tone',
        },
      ],
      'note': '',
    });
  }

  test('the result is checked and kept beside the audio', () async {
    final read = await saved('A今日');
    final inputs = <Object?>[];
    messenger.setMockMethodCallHandler(host, (call) async {
      inputs.add((call.arguments as Map)['digest']);
      return answer(call);
    });
    const feedback = ReadFeedback();
    expect(await feedback.open(read), isTrue);
    final kept =
        jsonDecode(ReadFeedback.fileOf(read).readAsStringSync()) as Map;
    expect(kept['text'], 'A今日');
    expect(kept['verdict'], 'reject');
    expect((kept['marks'] as List).single, {
      'start': 2,
      'end': 3,
      'verdict': 'reject',
      'note': null,
    });
    await feedback.open(read);
    expect(inputs.toSet(), hasLength(1), reason: 'the draft is found again');

    // The read is still whole, and its feedback goes with it.
    final listed = (await library.list()).single;
    expect((listed.invalid, listed.missing), (false, false));
    await library.delete(listed);
    expect(ReadFeedback.fileOf(read).existsSync(), isFalse);
  });

  test('notes that do not fit are refused, and the draft goes', () async {
    final read = await saved('今日');
    final calls = <MethodCall>[];
    messenger.setMockMethodCallHandler(host, (call) async {
      calls.add(call);
      if (call.method == 'forget') return null;
      return answer(call).replaceFirst('wrong tone', 'n' * 3900);
    });
    await expectLater(
      const ReadFeedback().open(read),
      throwsA(isA<FeedbackNotesTooLong>()),
    );
    expect(ReadFeedback.fileOf(read).existsSync(), isFalse);
    await const ReadFeedback().forget(read);
    expect(calls.map((c) => c.method), ['open', 'forget']);
    expect(
      (calls.last.arguments as Map)['digest'],
      (calls.first.arguments as Map)['digest'],
    );
  });

  test('a closed page or a result for another read saves nothing', () async {
    final read = await saved('今日');
    messenger.setMockMethodCallHandler(host, (_) async => null);
    expect(await const ReadFeedback().open(read), isFalse);
    messenger.setMockMethodCallHandler(
      host,
      (call) async => answer(call, digest: 'a' * 64),
    );
    await expectLater(
      const ReadFeedback().open(read),
      throwsA(isA<FormatException>()),
    );
    expect(ReadFeedback.fileOf(read).existsSync(), isFalse);
  });

  test('a read that does not fit the page is refused', () async {
    final read = await saved('今日');
    final file = File(read.audioPath).openSync(mode: FileMode.append);
    file.truncateSync(12000000);
    file.closeSync();
    await expectLater(
      const ReadFeedback().open(read),
      throwsA(isA<ReadTooLongForFeedback>()),
    );
  });

  testWidgets('Saved reads gives feedback, then offers to share it', (
    tester,
  ) async {
    final read = (await tester.runAsync(() => saved('今日')))!;
    messenger.setMockMethodCallHandler(host, (call) async => answer(call));
    const files = MethodChannel('ggtts/read_files');
    final shared = <MethodCall>[];
    messenger.setMockMethodCallHandler(files, (call) async {
      if (call.method == 'canSaveToMusic') return true;
      shared.add(call);
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(files, null));
    Future<void> until(Finder finder) async {
      for (var i = 0; i < 500 && finder.evaluate().isEmpty; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 10)),
        );
        await tester.pump(const Duration(milliseconds: 50));
      }
      expect(finder, findsOneWidget);
    }

    Future<void> choose(String item) async {
      await until(
        find.byWidgetPredicate((w) => w is PopupMenuButton && w.enabled),
      );
      await tester.tap(find.byTooltip('Read options'));
      await until(find.text(item));
      await tester.pump(const Duration(seconds: 1));
      await tester.tap(find.text(item));
      await tester.pump(const Duration(seconds: 1));
    }

    await tester.pumpWidget(
      MaterialApp(
        home: SavedReadsPage(
          library: library,
          files: const ReadFiles(),
          feedback: const ReadFeedback(),
        ),
      ),
    );
    await choose('Give feedback');
    await until(find.textContaining('Feedback saved on this phone'));
    await choose('Share feedback');
    for (var i = 0; i < 100 && shared.isEmpty; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
      await tester.pump();
    }
    expect(shared.single.method, 'share');
    expect(
      (shared.single.arguments as Map)['path'],
      ReadFeedback.fileOf(read).path,
    );
  });
}
