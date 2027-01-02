import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/app_title.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/chapter_picker.dart';
import 'package:ggtts_app/read_timing.dart';
import 'package:ggtts_app/read_timing_view.dart';
import 'package:ggtts_app/queue_status.dart';

import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/playback_timeline.dart';

import '../integration_test/flow_display_settings.dart';

import 'package:ggtts_app/saved_reads_page.dart';
import 'package:ggtts_app/piece_explanation.dart';

import 'recovery_page_test.dart' show FakeReads;
import 'read_timing_fixture.dart';

void main() {
  const hk = Locale.fromSubtags(
    languageCode: 'zh',
    scriptCode: 'Hant',
    countryCode: 'HK',
  );
  Widget host(Widget child, {Locale locale = hk}) => MaterialApp(
    locale: locale,
    supportedLocales: AppLocalizations.supportedLocales,
    localizationsDelegates: [
      AppLocalizations.delegate,
      ...GlobalMaterialLocalizations.delegates,
    ],
    home: Scaffold(body: child),
  );
  testWidgets('flow collector sees English queue and RTF on both platforms', (
    tester,
  ) async {
    final platform = tester.binding.platformDispatcher;
    addTearDown(platform.clearLocalesTestValue);
    for (final locale in [hk, const Locale('en')]) {
      platform.localesTestValue = [locale];
      await tester.pumpWidget(
        ReadApp(
          key: ValueKey(locale),
          openDisplaySettings: flowDisplaySettings,
          home: const Scaffold(
            body: Column(
              children: [
                SoftwareQueueStatus(
                  value: QueueDisplay(QueueDisplayState.empty),
                ),
                PlaybackTimeline(deliveries: [DeliveryTiming(200, 400)]),
              ],
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Buffer empty'), findsOneWidget);
      expect(
        tester.widget<Text>(find.byKey(const Key('real_time_summary'))).data,
        'RTF 0.50: generation time 0.2 s for 0.4 s of audio',
      );
    }
  });

  test('Both languages supply each visible supporting message', () {
    Map<String, dynamic> arb(String lang) =>
        jsonDecode(File('lib/l10n/app_$lang.arb').readAsStringSync())
            as Map<String, dynamic>;
    final en = arb('en');
    final zh = arb('zh_Hant_HK');
    final keys = en.keys.where((k) => k.startsWith('view'));
    expect(keys.length, greaterThan(100));
    expect(zh.keys.where((k) => k.startsWith('view')), unorderedEquals(keys));
    for (final key in keys) {
      expect((zh[key] as String).trim(), isNotEmpty, reason: key);
    }
  });
  testWidgets('HK missing metadata and empty library at enlarged size', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(360, 780);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final reads = FakeReads()..pending.clear();
    Widget page() => host(
      MediaQuery(
        data: const MediaQueryData(
          size: Size(360, 780),
          textScaler: TextScaler.linear(1.5),
        ),
        child: SavedReadsPage(key: UniqueKey(), library: reads),
      ),
    );
    await tester.pumpWidget(page());
    await tester.pumpAndSettle();
    expect(find.textContaining('無法取得詳細資料'), findsOneWidget);
    expect(tester.takeException(), isNull);
    reads.reads.clear();
    await tester.pumpWidget(page());
    await tester.pumpAndSettle();
    expect(find.text('尚未儲存任何朗讀。'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('HK timing labels preserve observed and estimated values', (
    tester,
  ) async {
    await tester.pumpWidget(host(const SizedBox.shrink()));
    await tester.pumpAndSettle();
    final labels = AppLocalizations.of(tester.element(find.byType(Scaffold)));
    final snapshot = <String, Object?>{
      'pieces': [
        {
          'piece_id': 'a',
          'order': 0,
          'ranges': [],
          'stages': {
            'generate': {'status': 'observed', 'duration_ms': 5},
            'decode': {'status': 'estimated', 'offset_ms': 8},
            'judge': {'status': 'not_applicable'},
          },
        },
      ],
      'output_observations': [
        {'piece_id': 'a', 'order': 0, 'accepted_frames': 320},
      ],
    };
    final values = explainTimingPiece(
      snapshot,
      0,
      verifiedSpan: false,
      notApplicable: labels.viewNotApplicable,
      durationLabel: labels.viewDurationLabel,
      estimateLabel: labels.viewEstimateLabel,
      frameLabel: labels.viewFrameLabel,
    );
    expect(values['Generation'], '長度 5 ms');
    expect(values['Decode'], '8 ms（估計）');
    expect(values['Judge'], '不適用');
    expect(values['Accepted by FIFO'], '320 個音訊幀');
    expect(
      explainTimingPiece(snapshot, 0, verifiedSpan: false)['Decode'],
      '8 ms (estimated)',
    );
  });

  testWidgets('HK chapter picker preserves Cantonese source and Jyutping', (
    tester,
  ) async {
    const title = '粵語 jyut6 jyu5';
    await tester.pumpWidget(
      host(const ChapterPicker(titles: [title], selected: 0)),
    );
    await tester.pumpAndSettle();
    expect(find.text('章節'), findsOneWidget);
    expect(find.text(title), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('chapter_search')),
      'unmatched',
    );
    await tester.pumpAndSettle();
    expect(find.text('找不到相符的章節'), findsOneWidget);
  });
  testWidgets(
    'HK unknown queue never reads as zero; switching restores English',
    (tester) async {
      const child = SoftwareQueueStatus(
        value: QueueDisplay(QueueDisplayState.unknown),
      );
      await tester.pumpWidget(host(child));
      await tester.pumpAndSettle();
      expect(find.text('無法取得輸出佇列'), findsOneWidget);
      await tester.pumpWidget(host(child, locale: const Locale('en')));
      await tester.pumpAndSettle();
      expect(find.text('Output queue unavailable'), findsOneWidget);
    },
  );
  testWidgets('HK timing chart labels preserve model identifiers', (
    tester,
  ) async {
    final snapshot = const ReadTimingReducer().reduce(
      ReadTimingTrace.parseJsonLines(annotatedTwoPieceTrace),
    );
    await tester.pumpWidget(
      host(
        PlaybackTimingPanel(
          snapshot: snapshot,
          inputText: '',
          language: 'yue',
          voice: 'hk_voice_343',
          decoder: 'litert-gpu-fp16',
          audioAvailable: false,
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('播放診斷'), findsOneWidget);
    expect(find.textContaining('hk_voice_343'), findsOneWidget);
    expect(find.textContaining('沒有已儲存的音訊'), findsOneWidget);
    expect(find.text('片段時間及輸出'), findsOneWidget);
  });

  testWidgets(
    'HK app bar shows 豬豬TTS with pig snout while English stays ggtts',
    (tester) async {
      await tester.pumpWidget(host(const AppTitle()));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('app_title_hk')), findsOneWidget);
      expect(find.byKey(const Key('pig_snout_mark')), findsOneWidget);
      expect(find.text('ggtts'), findsNothing);

      await tester.pumpWidget(
        host(const AppTitle(), locale: const Locale('en')),
      );
      await tester.pumpAndSettle();
      expect(find.text('ggtts'), findsOneWidget);
      expect(find.byKey(const Key('pig_snout_mark')), findsNothing);
    },
  );
}
