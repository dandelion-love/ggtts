import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// Opens the reader's toolbar menu and picks the benchmark, as a person does.
Future<void> openBenchmark(WidgetTester tester) async {
  await tester.tap(find.byKey(const Key('reader_menu')));
  // Not until settled: a read in progress animates without end.
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
  await tester.tap(find.text('Benchmark current model'));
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
