import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/book_chapter_view.dart';

void main() {
  testWidgets('keeps spoken text visible deep inside a long paragraph', (
    tester,
  ) async {
    final text = '${'word ' * 500}TARGET ${'word ' * 100}';
    final start = text.indexOf('TARGET');
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Center(
            child: SizedBox(
              width: 300,
              height: 240,
              child: BookChapterView(
                text: text,
                highlightStart: start,
                highlightEnd: start + 6,
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    final editable = tester
        .state<EditableTextState>(
          find.descendant(
            of: find.byKey(const Key('active_spoken_text')),
            matching: find.byType(EditableText),
          ),
        )
        .renderEditable;
    final caret = editable.localToGlobal(
      editable.getLocalRectForCaret(TextPosition(offset: start)).center,
    );
    final viewport = tester.getRect(find.byType(ListView));
    expect(
      viewport.contains(caret),
      isTrue,
      reason: 'the highlighted text should be in view',
    );
  });
  testWidgets(
    'following stays visible in a later block at enlarged text size',
    (tester) async {
      final text = '${'word ' * 1000}TARGET ${'word ' * 100}';
      final start = text.indexOf('TARGET');
      await tester.pumpWidget(
        MaterialApp(
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(textScaler: const TextScaler.linear(2)),
            child: child!,
          ),
          home: Scaffold(
            body: Center(
              child: SizedBox(
                width: 300,
                height: 240,
                child: BookChapterView(
                  text: text,
                  highlightStart: start,
                  highlightEnd: start + 6,
                ),
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final editable = tester
          .state<EditableTextState>(
            find.descendant(
              of: find.byKey(const Key('active_spoken_text')),
              matching: find.byType(EditableText),
            ),
          )
          .renderEditable;
      final caret = editable.localToGlobal(
        editable
            .getLocalRectForCaret(TextPosition(offset: start - 4000))
            .center,
      );
      expect(tester.getRect(find.byType(ListView)).contains(caret), isTrue);
    },
  );
  testWidgets('scrolls to and highlights a distant spoken paragraph', (
    tester,
  ) async {
    final paragraphs = List.generate(1000, (i) => 'Paragraph $i');
    final text = paragraphs.join('\n');
    final start = text.indexOf('Paragraph 920');
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: BookChapterView(
            text: text,
            highlightStart: start,
            highlightEnd: start + 'Paragraph 920'.length,
          ),
        ),
      ),
    );
    for (var i = 0; i < 30; i++) {
      await tester.pump(const Duration(milliseconds: 20));
    }
    expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
    expect(
      tester
          .widget<SelectableText>(find.byKey(const Key('active_spoken_text')))
          .textSpan!
          .toPlainText(),
      'Paragraph 920',
    );
  });
  testWidgets('lays out long chapters lazily and reaches the last paragraph', (
    tester,
  ) async {
    final text = List.generate(3000, (i) => 'Paragraph $i').join('\n');
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(body: BookChapterView(text: text)),
      ),
    );
    expect(find.text('Paragraph 0'), findsOneWidget);
    expect(find.text('Paragraph 2999'), findsNothing);
    final scroll = tester.state<ScrollableState>(
      find
          .descendant(
            of: find.byType(ListView),
            matching: find.byType(Scrollable),
          )
          .first,
    );
    scroll.position.jumpTo(scroll.position.maxScrollExtent);
    await tester.pumpAndSettle();
    expect(find.text('Paragraph 2999'), findsOneWidget);
  });

  testWidgets('does not split a surrogate pair in a long paragraph', (
    tester,
  ) async {
    final text = '${'a' * 3999}😀tail';
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(body: BookChapterView(text: text)),
      ),
    );
    expect(
      tester.widget<SelectableText>(find.byType(SelectableText).first).data,
      'a' * 3999,
    );
    final scroll = tester.state<ScrollableState>(
      find
          .descendant(
            of: find.byType(ListView),
            matching: find.byType(Scrollable),
          )
          .first,
    );
    scroll.position.jumpTo(scroll.position.maxScrollExtent);
    await tester.pumpAndSettle();
    expect(find.text('😀tail'), findsOneWidget);
  });

  testWidgets('opening a different book starts its chapter at the top', (
    tester,
  ) async {
    Widget reader(String title) => MaterialApp(
      home: Scaffold(
        body: BookChapterView(
          text: List.generate(500, (i) => '$title paragraph $i').join('\n'),
        ),
      ),
    );
    await tester.pumpWidget(reader('First'));
    final scroll = tester.state<ScrollableState>(
      find
          .descendant(
            of: find.byType(ListView),
            matching: find.byType(Scrollable),
          )
          .first,
    );
    scroll.position.jumpTo(scroll.position.maxScrollExtent);
    await tester.pumpAndSettle();
    expect(find.text('First paragraph 0'), findsNothing);
    await tester.pumpWidget(reader('Second'));
    await tester.pumpAndSettle();
    expect(find.text('Second paragraph 0'), findsOneWidget);
  });

  testWidgets('following can jump repeatedly through a long chapter', (
    tester,
  ) async {
    final text = List.generate(3000, (i) => 'Paragraph $i').join('\n');
    Widget reader(int index) {
      final line = 'Paragraph $index';
      final start = text.indexOf('$line\n');
      return MaterialApp(
        home: Scaffold(
          body: BookChapterView(
            text: text,
            highlightStart: start,
            highlightEnd: start + line.length,
          ),
        ),
      );
    }

    for (final index in [2500, 300, 1900, 42]) {
      await tester.pumpWidget(reader(index));
      for (var i = 0; i < 30; i++) {
        await tester.pump(const Duration(milliseconds: 20));
      }
      final active = tester.widget<SelectableText>(
        find.byKey(const Key('active_spoken_text')),
      );
      expect(active.textSpan!.toPlainText(), 'Paragraph $index');
    }
  });
}
