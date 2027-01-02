import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_widgetbook/phone_preview.dart';
import 'package:ggtts_widgetbook/preview_files.dart';
import 'package:material_ui/material_ui.dart';

const _piece = Duration(seconds: 2);

Future<void> _open(
  WidgetTester tester,
  PhoneScenario scenario, {
  bool hk = false,
}) async {
  tester.view.physicalSize = const Size(410, 900);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      locale: hk
          ? const Locale.fromSubtags(
              languageCode: 'zh',
              scriptCode: 'Hant',
              countryCode: 'HK',
            )
          : const Locale('en'),
      supportedLocales: AppLocalizations.supportedLocales,
      localizationsDelegates: [
        AppLocalizations.delegate,
        ...GlobalMaterialLocalizations.delegates,
      ],
      home: PhonePreview(scenario: scenario),
    ),
  );
  await tester.pump();
  await tester.pump();
}

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.tap(finder);
  // Not pumpAndSettle: a story may have its timer.
  for (var i = 0; i < 5; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

String _page(WidgetTester tester) =>
    tester.widget<TextField>(find.byType(TextField)).controller!.text;

final _queue = find.byKey(const Key('render_queue'));

void main() {
  usePreviewFiles();
  final shown = {
    PhoneScenario.shared: ('Use shared text', '使用分享的文字'),
    PhoneScenario.queue: ('3 passages to render', '3 段文字等候生成'),
    PhoneScenario.running: ('Stop', '停止'),
    PhoneScenario.failed: (
      '1 could not be rendered. 1 waits for another model or voice file.',
      '1 段未能生成。 1 段等候另一個模型或聲音檔案。',
    ),
    PhoneScenario.options: ('Saved reads', '已儲存的朗讀'),
  };
  for (final hk in [false, true]) {
    for (final scenario in PhoneScenario.values) {
      testWidgets('${scenario.title} opens, Hong Kong: $hk', (tester) async {
        await _open(tester, scenario, hk: hk);
        final (en, zh) = shown[scenario]!;
        expect(find.text(hk ? zh : en), findsOneWidget);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      });
    }
  }

  testWidgets('Shared text leaves the page alone until it is used', (
    tester,
  ) async {
    await _open(tester, PhoneScenario.shared);
    expect(_page(tester), 'The passage that was already on the page.');
    await _tap(tester, find.text('Use shared text'));
    expect(_page(tester), startsWith('The last ferry leaves at nine.'));
    expect(find.text('Use shared text'), findsNothing);

    await tester.pumpWidget(const SizedBox.shrink());
    await _open(tester, PhoneScenario.shared);
    await _tap(tester, find.text('Discard shared text'));
    expect(_page(tester), 'The passage that was already on the page.');
  });

  testWidgets('A passage is added to the queue and removed from it', (
    tester,
  ) async {
    await _open(tester, PhoneScenario.queue);
    await tester.enterText(find.byType(TextField), 'One more.');
    await tester.pump();
    await _tap(tester, find.byTooltip('Render later'));
    expect(find.text('4 passages to render'), findsOneWidget);
    await _tap(tester, _queue);
    await _tap(tester, find.byTooltip('Remove from the queue').last);
    await _tap(tester, find.text('Close'));
    expect(find.text('3 passages to render'), findsOneWidget);
  });

  testWidgets('The queue renders each passage, and Stop keeps the one in hand', (
    tester,
  ) async {
    await _open(tester, PhoneScenario.running);
    // The open list follows the queue.
    await _tap(tester, _queue);
    Finder now(String id) => find.descendant(
      of: find.byKey(ValueKey('queued-$id')),
      matching: find.text('Rendering now'),
    );
    expect(now('0'), findsOneWidget);
    await tester.pump(_piece);
    expect(now('1'), findsOneWidget);
    await _tap(tester, find.text('Close'));
    expect(find.text('2 passages to render'), findsOneWidget);
    await _tap(tester, find.text('Stop'));
    await tester.pump(_piece);
    expect(find.text('2 passages to render'), findsOneWidget);
    await _tap(tester, find.text('Start'));
    await tester.pump(_piece);
    await tester.pump(_piece);
    expect(_queue, findsNothing);
    expect(find.text('2 passages are in Saved reads.'), findsOneWidget);
  });

  testWidgets('A failed passage says why and is tried again with Start', (
    tester,
  ) async {
    await _open(tester, PhoneScenario.failed);
    await _tap(tester, _queue);
    expect(
      find.textContaining('The read could not be completed.'),
      findsOneWidget,
    );
    expect(find.text('Waits for the model it was added with'), findsOneWidget);
    await _tap(tester, find.text('Close'));
    await _tap(tester, find.text('Start'));
    await tester.pump(_piece);
    await tester.pump(_piece);
    // The one for another model is still there.
    expect(find.text('1 passage to render'), findsOneWidget);
    expect(find.text('2 passages are in Saved reads.'), findsOneWidget);
  });

  testWidgets('Read options has Share, Save to Music and feedback', (
    tester,
  ) async {
    await _open(tester, PhoneScenario.options);
    final options = find.byTooltip('Read options').first;
    await _tap(tester, options);
    expect(find.text('Share'), findsOneWidget);
    expect(find.text('Share feedback'), findsNothing);
    await _tap(tester, find.text('Save to Music'));
    expect(find.textContaining('ggtts 0.flac'), findsOneWidget);
    await _tap(tester, options);
    await _tap(tester, find.text('Give feedback'));
    expect(find.textContaining('Feedback saved on this phone.'), findsOneWidget);
    await _tap(tester, options);
    expect(find.text('Share feedback'), findsOneWidget);
  });
}
