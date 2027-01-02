import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/chapter_picker.dart';
import 'package:ggtts_app/export_format_picker.dart';
import 'package:ggtts_app/reader_sheet.dart';

void main() {
  testWidgets('navigates long chapter titles on a narrow enlarged display', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    int? selected;
    await tester.pumpWidget(
      MaterialApp(
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: const TextScaler.linear(2)),
          child: child!,
        ),
        home: Scaffold(
          body: Builder(
            builder: (context) => TextButton(
              onPressed: () async {
                selected = await showReaderSheet<int>(
                  context,
                  builder: (_) => ChapterPicker(
                    titles: List.generate(
                      1000,
                      (i) => 'Section ${i + 1}: a very long chapter title',
                    ),
                    selected: 897,
                  ),
                );
              },
              child: const Text('Open'),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    await tester.enterText(find.byKey(const Key('chapter_search')), '999');
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    await tester.tap(find.byKey(const ValueKey('chapter_option_998')));
    await tester.pumpAndSettle();
    expect(selected, 998);
    expect(tester.takeException(), isNull);
  });
  testWidgets('opens at the current chapter and searches from the top', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: ChapterPicker(
            titles: List.generate(1000, (i) => 'Section ${i + 1}'),
            selected: 897,
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('chapter_option_897')), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('chapter_search')),
      'Section 2',
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('chapter_option_1')), findsOneWidget);
    await tester.enterText(find.byKey(const Key('chapter_search')), '');
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('chapter_option_897')), findsOneWidget);
  });

  testWidgets('keeps the current chapter visible with enlarged text', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: const TextScaler.linear(2)),
          child: child!,
        ),
        home: Scaffold(
          body: ChapterPicker(
            titles: List.generate(1000, (i) => 'Section ${i + 1}'),
            selected: 897,
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('chapter_option_897')), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets(
    'searches a long table of contents and returns the selected chapter',
    (tester) async {
      int? selected;
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: Builder(
              builder: (context) => TextButton(
                onPressed: () async {
                  selected = await showReaderSheet<int>(
                  context,
                    builder: (_) => ChapterPicker(
                      titles: List.generate(1000, (i) => 'Section ${i + 1}'),
                      selected: 0,
                    ),
                  );
                },
                child: const Text('Open'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('chapter_option_999')), findsNothing);
      await tester.enterText(
        find.byKey(const Key('chapter_search')),
        'Section 999',
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('chapter_option_998')), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('chapter_option_998')));
      await tester.pumpAndSettle();
      expect(selected, 998);
    },
  );

  for (final width in const [360.0, 1200.0]) {
    testWidgets('#1563: the lists are sheets with a handle and Close: $width', (
      tester,
    ) async {
      tester.view.physicalSize = Size(width, 780);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      for (final list in const <Widget>[
        ChapterPicker(titles: ['One', 'Two'], selected: 0),
        ExportFormatPicker(book: 'A book'),
      ]) {
        await tester.pumpWidget(
          MaterialApp(
            home: Scaffold(
              body: Builder(
                builder: (context) => TextButton(
                  onPressed: () =>
                      showReaderSheet<Object>(context, builder: (_) => list),
                  child: const Text('Open'),
                ),
              ),
            ),
          ),
        );
        await tester.tap(find.text('Open'));
        await tester.pumpAndSettle();
        final sheet = find.byType(BottomSheet);
        expect(tester.widget<BottomSheet>(sheet).showDragHandle, isTrue);
        expect(tester.getSize(find.byWidget(list)).width, lessThanOrEqualTo(640));
        expect(tester.takeException(), isNull);
        await tester.tap(find.byKey(const Key('sheet_close')));
        await tester.pumpAndSettle();
        expect(sheet, findsNothing);
      }
    });
  }
}
