import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:material_ui/material_ui.dart';

/// Settings with nothing in them, for a test that only opens the page.
class EmptySettings extends SettingsStore {
  EmptySettings() : super(File('/unused'));
  @override
  Future<Map<String, Object?>> load() async => {};
}

/// Opens Settings and picks [tool] in it, as a person does. The button waits
/// for the page to finish what it is doing.
Future<void> openTool(WidgetTester tester, Key tool) async {
  final item = find.byKey(tool);
  final settings = find.ancestor(
    of: find.byIcon(Icons.settings),
    matching: find.byType(IconButton),
  );
  for (var i = 0; i < 200 && item.evaluate().isEmpty; i++) {
    if (find.byType(SettingsPage).evaluate().isEmpty &&
        tester.widget<IconButton>(settings).onPressed != null) {
      await tester.tap(settings);
    }
    // Not until settled: a read in progress animates without end.
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 20)),
    );
  }
  await tester.ensureVisible(item);
  await tester.pump();
  await tester.tap(item);
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

/// Opens the benchmark's choices: Settings closes, and the reader asks.
Future<void> openBenchmark(WidgetTester tester) async {
  await openTool(tester, const Key('open_benchmark'));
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

/// Opens the menu beside the page's title and picks [item] there.
Future<void> pickInMenu(WidgetTester tester, Finder item) async {
  final menu = find.byKey(const Key('page_menu'));
  await tester.ensureVisible(menu);
  await tester.pump();
  await tester.tap(menu);
  // Not until settled: a read in progress animates without end.
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
  await tester.tap(item);
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

Future<void> tapExport(WidgetTester tester) =>
    pickInMenu(tester, find.byKey(const Key('export_book')));

Future<void> changeBook(WidgetTester tester) =>
    pickInMenu(tester, find.byKey(const Key('change_book')));

/// Turns the timing trace of the next read on or off.
Future<void> toggleDiagnostics(WidgetTester tester) async {
  await openTool(tester, const Key('playback_diagnostics'));
  await tester.pageBack();
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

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

/// Leaves Settings with the choices made: what loads the model again is applied,
/// and the rest is kept already.
Future<void> applySettings(WidgetTester tester) async {
  FocusManager.instance.primaryFocus?.unfocus();
  await tester.pump();
  final apply = find.byKey(const Key('apply_settings'));
  if (apply.evaluate().isEmpty) {
    await tester.binding.handlePopRoute();
  } else {
    await tester.ensureVisible(apply);
    await tester.tap(apply);
  }
  await tester.pump();
}

/// Folds the reader's controls. With no read the page has no control for it,
/// but it may start folded, so a test can still ask for that state.
Future<void> foldControls(WidgetTester tester) async {
  final fold = find.byKey(const Key('player_collapse'));
  if (fold.evaluate().isEmpty) {
    (tester.state(find.byType(ReadPage)) as dynamic).foldControls();
  } else {
    await tester.ensureVisible(fold);
    await tester.tap(fold);
  }
  await tester.pump();
}
