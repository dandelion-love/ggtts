import 'dart:convert';
import 'dart:ui' show FakeViewPadding;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/android_epub_import.dart';
import 'package:ggtts_app/android_epub_inspection.dart';
import 'package:ggtts_app/book_chapter_view.dart';
import 'package:ggtts_app/main.dart';

// The text-focused reader (#1300).

/// Galaxy Z Fold3 displays, in physical pixels, at its default density (420
/// dpi, 2.625 device pixels a logical pixel), with the status and navigation
/// bars it keeps on screen.
const _dpr = 2.625;
const _folded = Size(832, 2268);
const _unfolded = Size(1768, 2208);
const _bars = FakeViewPadding(top: 63, bottom: 126);

final _paragraphs = List.generate(80, (i) => 'Paragraph $i of the story.');

String get _plan => jsonEncode({
  'format': 'ggtts-book-chapters/1',
  'title': 'Taipei Story (Deluxe Limited Edition)',
  'chapters': [
    for (final title in ['One', 'Two'])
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

Widget _reader({Map<String, Object?>? caps, bool? export}) => MaterialApp(
  home: ReadPage(
    offlineExportEnabledOverride: export,
    loadSettings: () async => {},
    prepare: (_) async => {
      'schema': <String, Object?>{
        'properties': {
          'load': {
            'properties': {'speaker': {}},
          },
        },
      },
      'capabilities':
          caps ??
          {
            'family': 'voxcpm',
            'speakers': ['Ava'],
          },
    },
    androidEpubImport: () => AndroidEpubImport(
      pick: () async => {'handle': 'owned', 'path': 'snapshot'},
      release: (_) async => true,
      cancelPicker: () async {},
      inspector: () => AndroidEpubInspection.forTesting(
        () => 1,
        (_) {},
        (_) {},
        (_, _) async => _plan,
      ),
    ),
  ),
);

Future<void> _openBook(WidgetTester tester) async {
  await tester.ensureVisible(find.byTooltip('Open EPUB'));
  await tester.tap(find.byTooltip('Open EPUB'));
  await tester.pumpAndSettle();
}

void _display(WidgetTester tester, Size size) {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = _dpr;
  tester.view.padding = _bars;
  tester.view.viewPadding = _bars;
  addTearDown(tester.view.reset);
}

/// Shows paragraph [i] of the first chapter as the spoken range.
Future<void> _speakParagraph(WidgetTester tester, int i) async {
  final start = _paragraphs
      .take(i)
      .fold<int>(0, (sum, p) => sum + p.length + 1);
  final page = tester.state(find.byType(ReadPage)) as ReplayHandoffObservation;
  await tester.runAsync(
    () => page.diagnosticActionForTesting('preview_follow', {
      'chapter': 0,
      'start': start,
      'end': start + _paragraphs[i].length,
    }),
  );
  for (var n = 0; n < 30; n++) {
    await tester.pump(const Duration(milliseconds: 20));
  }
}

/// The spoken paragraph is on screen, inside the text block's viewport.
void _expectSpokenVisible(WidgetTester tester, int i) {
  final spoken = find.byKey(const Key('active_spoken_text'));
  expect(spoken, findsOneWidget);
  expect(
    tester.widget<SelectableText>(spoken).textSpan!.toPlainText(),
    _paragraphs[i],
  );
  final view = tester.getRect(find.byType(BookChapterView));
  final rect = tester.getRect(spoken);
  expect(
    view.top <= rect.top && rect.bottom <= view.bottom,
    isTrue,
    reason: '$rect within $view',
  );
}

void main() {
  testWidgets(
    'AC1: a ready model collapses to one line and expands on request',
    (tester) async {
      _display(tester, _unfolded);
      await tester.pumpWidget(_reader());
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('model_line')), findsOneWidget);
      expect(
        find.descendant(
          of: find.byKey(const Key('model_line')),
          matching: find.textContaining('voxcpm'),
        ),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: find.byKey(const Key('model_line')),
          matching: find.byKey(const Key('model_state')),
        ),
        findsOneWidget,
      );
      // The voice, device profile and optimisation controls are behind it.
      expect(find.byKey(const Key('voice')), findsNothing);
      expect(find.byKey(const Key('device_profile')), findsNothing);
      expect(find.byKey(const Key('optimize_for_device')), findsNothing);
      expect(
        tester.getSize(find.byKey(const Key('model_panel'))).height,
        lessThan(100),
      );

      // Anywhere on the line, not only its button (#1514).
      await tester.tap(find.byKey(const Key('model_state')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('model_line')), findsNothing);
      expect(find.byKey(const Key('voice')), findsOneWidget);
      expect(find.byKey(const Key('device_profile')), findsOneWidget);
      expect(find.byKey(const Key('optimize_for_device')), findsOneWidget);

      await tester.tap(find.byKey(const Key('model_collapse')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('model_line')), findsOneWidget);
      expect(find.byKey(const Key('voice')), findsNothing);
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets('AC1: the card stays whole until a model is ready', (
    tester,
  ) async {
    _display(tester, _unfolded);
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: () async => {},
          prepare: (_) async => throw StateError('no model'),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('model_line')), findsNothing);
    expect(find.byKey(const Key('model_expand')), findsNothing);
    expect(find.byKey(const Key('model_state')), findsOneWidget);
  });

  testWidgets('AC2: title, chapter selection and text are one block', (
    tester,
  ) async {
    // Low enough that the page scrolls: unfolded, a book now fits (#1561).
    _display(tester, const Size(1768, 1600));
    await tester.pumpWidget(_reader());
    await tester.pumpAndSettle();
    await _openBook(tester);
    final block = find.byKey(const Key('book_block'));
    for (final part in [
      find.text('Taipei Story (Deluxe Limited Edition)'),
      find.byKey(const Key('page_menu')),
      find.byKey(const Key('chapter')),
      find.byType(BookChapterView),
    ]) {
      expect(find.descendant(of: block, matching: part), findsOneWidget);
    }
    // The book's menu and the chapter picker sit above the text, in its header.
    final text = tester.getRect(find.byType(BookChapterView));
    expect(
      tester.getRect(find.byKey(const Key('page_menu'))).bottom,
      lessThanOrEqualTo(text.top),
    );
    expect(
      tester.getRect(find.byKey(const Key('chapter'))).bottom,
      lessThanOrEqualTo(text.top),
    );
    // One block: scrolling the page moves its header and its text together.
    final header = tester.getRect(find.byKey(const Key('page_menu'))).top;
    await tester.drag(
      find.byKey(const Key('reader_content')),
      const Offset(0, -120),
    );
    await tester.pumpAndSettle();
    final moved = header - tester.getRect(find.byKey(const Key('page_menu'))).top;
    expect(moved, greaterThan(0));
    expect(
      text.top - tester.getRect(find.byType(BookChapterView)).top,
      closeTo(moved, 0.5),
    );
    expect(tester.takeException(), isNull);
  });

  for (final (name, size) in [('folded', _folded), ('unfolded', _unfolded)]) {
    testWidgets('AC3: focus mode gives the text 70% of a $name Fold3', (
      tester,
    ) async {
      _display(tester, size);
      await tester.pumpWidget(_reader());
      await tester.pumpAndSettle();
      await _openBook(tester);
      await tester.ensureVisible(find.byKey(const Key('enter_focus')));
      await tester.tap(find.byKey(const Key('enter_focus')));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);

      expect(find.byKey(const Key('focus_mode')), findsOneWidget);
      // Model, voice and engine selection are hidden.
      for (final hidden in [
        'model_panel',
        'model_line',
        'voice',
        'advanced_panel',
        'activity_controls',
      ]) {
        expect(find.byKey(Key(hidden)), findsNothing, reason: hidden);
      }
      expect(find.byType(AppBar), findsNothing);
      // One compact bar: Speak and Render, the position and the way out.
      expect(find.byKey(const Key('focus_speak')), findsOneWidget);
      expect(find.byKey(const Key('focus_render')), findsOneWidget);
      expect(find.text('1 / 2 · One'), findsOneWidget);
      expect(find.byKey(const Key('leave_focus')), findsOneWidget);

      final screen = size.height / _dpr;
      final text = tester.getSize(find.byType(BookChapterView)).height;
      expect(
        text / screen,
        greaterThanOrEqualTo(0.7),
        reason: '$text of $screen',
      );

      // One tap leaves.
      await tester.tap(find.byKey(const Key('leave_focus')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('focus_mode')), findsNothing);
      expect(find.byKey(const Key('model_panel')), findsOneWidget);

      // So does Back.
      await tester.ensureVisible(find.byKey(const Key('enter_focus')));
      await tester.tap(find.byKey(const Key('enter_focus')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('focus_mode')), findsOneWidget);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('focus_mode')), findsNothing);
      expect(find.byType(ReadPage), findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('AC3: pasted text can be read in focus mode too', (tester) async {
    _display(tester, _folded);
    await tester.pumpWidget(_reader());
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('text')), 'A pasted passage.');
    await tester.pump();
    await tester.ensureVisible(find.byKey(const Key('enter_focus')));
    await tester.tap(find.byKey(const Key('enter_focus')));
    await tester.pumpAndSettle();
    expect(
      find.descendant(
        of: find.byKey(const Key('focus_text')),
        matching: find.text('A pasted passage.'),
      ),
      findsOneWidget,
    );
    expect(tester.takeException(), isNull);
  });

  testWidgets(
    'AC4: the spoken sentence stays visible in normal and focus mode',
    (tester) async {
      _display(tester, _folded);
      await tester.pumpWidget(_reader());
      await tester.pumpAndSettle();
      await _openBook(tester);
      await tester.ensureVisible(find.byType(BookChapterView));
      await tester.pumpAndSettle();

      await _speakParagraph(tester, 60);
      _expectSpokenVisible(tester, 60);

      await tester.ensureVisible(find.byKey(const Key('enter_focus')));
      await tester.tap(find.byKey(const Key('enter_focus')));
      await tester.pumpAndSettle();
      _expectSpokenVisible(tester, 60);

      // The read moves on while focused, and the view follows.
      await _speakParagraph(tester, 75);
      _expectSpokenVisible(tester, 75);
      await _speakParagraph(tester, 5);
      _expectSpokenVisible(tester, 5);
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets('#1561: a book has the page, and one menu for what is done to it', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(360, 780);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      _reader(
        export: true,
        caps: {
          'family': 'voxcpm',
          'speakers': ['Ava'],
          'cancellable': true,
        },
      ),
    );
    await tester.pumpAndSettle();
    await _openBook(tester);
    final text = find.byType(BookChapterView);
    final block = tester.widget<DecoratedBox>(
      find.byKey(const Key('book_block')),
    );
    expect((block.decoration as BoxDecoration).border, isNull);
    final top = tester.getTopLeft(text).dy;
    debugPrint('#1561 the chapter starts at $top of 780 dp');
    // It was at 54% of the screen in the walk's picture of v1.1.10.
    expect(top, lessThan(780 * .42));
    for (final label in ['Export audiobook', 'Change book', 'Close book']) {
      expect(find.text(label), findsNothing, reason: label);
    }
    await tester.tap(find.byKey(const Key('page_menu')));
    await tester.pumpAndSettle();
    for (final label in ['Export audiobook', 'Change book', 'Close book']) {
      expect(find.text(label), findsOneWidget, reason: label);
    }
    expect(find.byKey(const Key('export_why')), findsNothing);
    await tester.tap(find.text('Close book'));
    await tester.pumpAndSettle();
    expect(text, findsNothing);
    await tester.tap(find.text('Undo'));
    await tester.pumpAndSettle();
    expect(text, findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('#1561: reading to the end is one chip that says its limit', (
    tester,
  ) async {
    _display(tester, _folded);
    await tester.pumpWidget(_reader());
    await tester.pumpAndSettle();
    await _openBook(tester);
    final chip = find.byKey(const Key('read_to_end'));
    final limit = find.byKey(const Key('read_to_end_limit'));
    expect(tester.widget<FilterChip>(chip).selected, isFalse);
    expect(limit, findsNothing);
    await tester.ensureVisible(chip);
    await tester.tap(chip);
    await tester.pumpAndSettle();
    expect(limit, findsOneWidget);
    final next = find.byTooltip('Next chapter');
    final before = tester.widget<BookChapterView>(find.byType(BookChapterView));
    await tester.ensureVisible(next);
    await tester.tap(next);
    await tester.pumpAndSettle();
    expect(
      tester.widget<BookChapterView>(find.byType(BookChapterView)).text,
      isNot(before.text),
    );
    expect(tester.widget<FilterChip>(chip).selected, isTrue);
    expect(limit, findsOneWidget);
  });

  testWidgets('#1561: the menu says why a book cannot be exported', (
    tester,
  ) async {
    _display(tester, _folded);
    await tester.pumpWidget(_reader(export: true));
    await tester.pumpAndSettle();
    await _openBook(tester);
    final menu = find.byKey(const Key('page_menu'));
    await tester.ensureVisible(menu);
    await tester.tap(menu);
    await tester.pumpAndSettle();
    final export = find.byKey(const Key('export_book'));
    expect(
      tester.widget<PopupMenuItem<VoidCallback>>(export).enabled,
      isFalse,
    );
    expect(
      find.text('This model cannot export an audiobook.'),
      findsOneWidget,
    );
    await tester.tapAt(const Offset(4, 4));
    await tester.pumpAndSettle();
    expect(find.byType(BookChapterView), findsOneWidget);
  });
}
