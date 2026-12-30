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
