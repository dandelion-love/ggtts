import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/immersive.dart';
import 'package:ggtts_app/immersive_audio.dart';
import 'package:ggtts_app/immersive_director.dart';
import 'package:ggtts_app/system_engine.dart';

void main() {
  test('quote boundaries preserve every character and only saved decisions affect chapter', () {
    final cues = splitCues('甲道：「甲！」 “乙？”然後。');
    expect(cues.map((c) => c.text).join(), '甲道：「甲！」 “乙？”然後。');
    final result = plan(
      cues,
      {
        '3': {'role': '甲', 'pause': 300},
      },
      {'甲': 'A'},
      'N',
    );
    expect(result.map((p) => p.voice), ['N', 'A', 'N', 'N', 'N']);
    expect(result.map((p) => p.pause), [0, 300, 0, 0, 0]);
  });
  test('alias reveal, explicit attribution and continuation', () {
    expect(attributed('過客問：', ['小雲', '阿海'], null), isNull);
    expect(attributed(demo.split('「').first, ['小雲', '阿海'], null), '小雲');
    expect(attributed('佢又話：', ['小雲', '阿海'], '小雲'), '小雲');
  });
  test('abstain and reject malformed distributions', () {
    Map row(double p, double q) => {
      'decision': {'answer': '0'},
      'probabilities': {
        'answer': {'0': p, '1': q},
      },
    };
    expect(decodeChoice(row(.7, .3), ['A']).label, unknown);
    expect(decodeChoice(row(.9, .1), ['A']).label, 'A');
    expect(() => decodeChoice(row(.9, .3), ['A']), throwsFormatException);
  });
  testWidgets('fold, unfold and reopen a reviewed book', (t) async {
    final root = Directory.systemTemp.createTempSync();
    addTearDown(() => root.deleteSync(recursive: true));
    addTearDown(() => t.binding.setSurfaceSize(null));
    Future<void> ready() async {
      await t.pump();
      for (
        var i = 0;
        i < 50 &&
            !t
                .widget<PopScope>(
                  find.byWidgetPredicate((w) => w is PopScope).first,
                )
                .canPop;
        i++
      ) {
        await t.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await t.pump(const Duration(milliseconds: 20));
      }
      expect(find.byType(LinearProgressIndicator), findsNothing);
      await t.pump(const Duration(milliseconds: 400));
    }

    Future<void> open() async {
      await t.pumpWidget(
        MaterialApp(
          home: Immersive(
            source: demo,
            start: 0,
            text: demo,
            root: root,
            voices: const ['A', 'B'],
            generated: false,
            document: null,
            engine: SystemEngine(android: false),
          ),
        ),
      );
      await ready();
    }

    await t.binding.setSurfaceSize(const Size(340, 740));
    await open();
    expect(find.text('Ask director'), findsOneWidget);
    await t.binding.setSurfaceSize(const Size(860, 760));
    await t.pump(const Duration(milliseconds: 400));
    await t.ensureVisible(find.text('Apply direction'));
    await t.tap(find.text('Apply direction'));
    await ready();
    expect(find.textContaining('1 reviewed'), findsOneWidget);
    await t.pumpWidget(const SizedBox());
    await open();
    expect(find.textContaining('1 reviewed'), findsOneWidget);
  });
}
