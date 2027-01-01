import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// Opens the reader's toolbar menu and picks the benchmark, as a person does.
Future<void> openBenchmark(WidgetTester tester) async {
  final item = find.widgetWithText(
    PopupMenuItem<VoidCallback>,
    'Benchmark current model',
  );
  for (var i = 0; ; i++) {
    await tester.tap(find.byKey(const Key('reader_menu')));
    // Not until settled: a read in progress animates without end.
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    if (i == 100 || tester.widget<PopupMenuItem<VoidCallback>>(item).enabled) {
      break;
    }
    // The page is still finishing something: close the menu and look again.
    await tester.tapAt(const Offset(4, 4));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 20)),
    );
  }
  await tester.tap(item);
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

/// Shows the decoder and the device profile on the voice card, if they are not
/// already there.
Future<void> showModelDetails(WidgetTester tester) async {
  final details = find.byKey(const Key('model_details'));
  if (find.text('Hide model details').evaluate().isNotEmpty) return;
  await tester.ensureVisible(details);
  await tester.pump();
  await tester.tap(details);
  await tester.pump();
}

/// Opens the toolbar menu and picks [item] there.
Future<void> pickInMenu(WidgetTester tester, Finder item) async {
  await tester.tap(find.byKey(const Key('reader_menu')));
  // Not until settled: a read in progress animates without end.
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
  await tester.tap(item);
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

/// Export audiobook: on the page with an open book, otherwise in the menu.
Future<void> tapExport(WidgetTester tester) async {
  final export = find.byKey(const Key('export_book'));
  if (export.evaluate().isEmpty) return pickInMenu(tester, export);
  await tester.ensureVisible(export);
  await tester.pump();
  await tester.tap(export);
  await tester.pump();
}

/// Turns the timing trace of the next read on or off.
Future<void> toggleDiagnostics(WidgetTester tester) =>
    pickInMenu(tester, find.byKey(const Key('playback_diagnostics')));

/// Opens the advanced part of Settings, if it is closed.
Future<void> openAdvancedSettings(WidgetTester tester) async {
  if (find.byKey(const Key('adaptive_buffer_ms')).evaluate().isNotEmpty) return;
  final advanced = find.byKey(const Key('advanced_settings'));
  await tester.ensureVisible(advanced);
  await tester.pumpAndSettle();
  await tester.tap(
    find.descendant(of: advanced, matching: find.byType(ListTile)).first,
  );
  await tester.pumpAndSettle();
}
