// Run explicitly from apps/flutter. See the screenshot recipe in README.md.
// Kept outside the *_test.dart glob because it writes documentation images.
import 'dart:convert';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/android_epub_import.dart';
import 'package:ggtts_app/android_epub_inspection.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/settings_store.dart';

class _Display extends SettingsStore {
  _Display(this.language) : super(File('unused'));
  final String language;
  @override
  Future<Map<String, Object?>> load() async => {'display_language': language};
}

const _paragraphs = [
  '天未光，碼頭邊間茶餐廳已經開咗門。阿澄拉開玻璃門，照舊坐喺窗邊，叫咗杯熱奶茶同一份厚多士。',
  '「今日咁早？」伙記放低杯茶，指住對面岸。海面仲有一層薄霧，淨係見到幾點燈光。',
  '「我想搭頭班船，去影日出。」',
  '佢打開相機袋，先至發現自己漏咗帶菲林。正當佢諗住跑返屋企，伙記喺收銀機下面拎咗個細細嘅鐵盒出嚟。',
  '「試吓呢筒。擺咗好多年，唔知仲影唔影到。」',
  '第一聲汽笛響起。阿澄揹起相機，沿住海旁跑，趕得切喺跳板收起之前上船。',
  '渡輪駛出避風塘，晨光劃開咗霧。佢舉起相機，鏡頭入面係碼頭、茶餐廳，同埋一個企喺門口揮手嘅人。',
];

String _book() => jsonEncode({
  'format': 'ggtts-book-chapters/1',
  'title': '海港散記',
  'chapters': [
    for (final title in ['頭班船', '碼頭嘅燈'])
      {
        'title': title,
        'skippable': false,
        'blocks': [
          for (final p in _paragraphs) {'text': p},
        ],
        'chunks': [
          for (var i = 0; i < _paragraphs.length; i++) {'paragraph': i},
        ],
      },
  ],
});

Future<void> _loadFont(String name, String path) async {
  final loader = FontLoader(name)
    ..addFont(File(path).readAsBytes().then((b) => ByteData.sublistView(b)));
  await loader.load();
}

void main() {
  late List<PublishedModel> models;
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async {
    final fonts =
        '${Platform.environment['FLUTTER_ROOT']}/bin/cache/artifacts/material_fonts';
    const hk = String.fromEnvironment('HK_FONT');
    if (hk.isEmpty) fail('Set HK_FONT to a Noto Sans HK font file.');
    // Flutter tests use a placeholder typeface. Supply real Hong Kong glyphs
    // under the family requested by the Material text theme.
    await _loadFont('Roboto', hk);
    await _loadFont('MaterialIcons', '$fonts/MaterialIcons-Regular.otf');
    WidgetsApp.debugAllowBannerOverride = false;
    // Without the library the reader falls back to an old model name.
    models = await loadPublishedModels();
    if (models.every((model) => model.edition == null)) {
      fail('Set GGTTS_LIB to the current ggtts library for its model names.');
    }
  });

  for (final focus in [false, true]) {
    final name = focus ? 'reader-focus' : 'reader';
    testWidgets('Capture $name', (tester) async {
      tester.view.physicalSize = const Size(440, 686);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      tester.platformDispatcher.platformBrightnessTestValue = focus
          ? Brightness.dark
          : Brightness.light;
      addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
      final screen = GlobalKey();
      await tester.pumpWidget(
        RepaintBoundary(
          key: screen,
          child: ReadApp(
            openDisplaySettings: () async =>
                _Display(focus ? 'zh-Hant-HK' : 'en'),
            home: ReadPage(
              loadSettings: () async => {},
              loadCatalogOverride: () async => models,
              // Linux hides the export that Android and Windows show.
              offlineExportEnabledOverride: true,
              prepare: (_) async => {
                'schema': <String, Object?>{},
                'capabilities': <String, Object?>{},
              },
              androidEpubImport: () => AndroidEpubImport(
                pick: () async => {'handle': 'preview', 'path': 'snapshot'},
                release: (_) async => true,
                cancelPicker: () async {},
                inspector: () => AndroidEpubInspection.forTesting(
                  () => 1,
                  (_) {},
                  (_) {},
                  (_, _) async => _book(),
                ),
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('model_line')), findsOneWidget);
      if (focus) {
        final open = find.byTooltip('開啟 EPUB');
        await tester.ensureVisible(open);
        await tester.tap(open);
        await tester.pumpAndSettle();
        final enter = find.byKey(const Key('enter_focus'));
        await tester.ensureVisible(enter);
        await tester.tap(enter);
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('focus_mode')), findsOneWidget);
        final page =
            tester.state(find.byType(ReadPage)) as ReplayHandoffObservation;
        final start = _paragraphs.first.length + 1;
        await tester.runAsync(
          () => page.diagnosticActionForTesting('preview_follow', {
            'chapter': 0,
            'start': start,
            'end': start + _paragraphs[1].length,
          }),
        );
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
      } else {
        await tester.enterText(
          find.byKey(const Key('text')),
          _paragraphs.take(2).join('\n\n'),
        );
        FocusManager.instance.primaryFocus?.unfocus();
        await tester.pumpAndSettle();
        expect(find.text('Speak'), findsOneWidget);
        expect(find.text('Render'), findsOneWidget);
      }
      expect(tester.takeException(), isNull);
      final boundary =
          screen.currentContext!.findRenderObject()! as RenderRepaintBoundary;
      await tester.runAsync(() async {
        final image = await boundary.toImage(pixelRatio: 2);
        final png = await image.toByteData(format: ui.ImageByteFormat.png);
        image.dispose();
        await File('../../docs/images/$name.png')
            .writeAsBytes(Uint8List.sublistView(png!));
      });
    });
  }
}
