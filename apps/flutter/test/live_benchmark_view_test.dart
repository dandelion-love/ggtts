import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/live_benchmark.dart';
import 'package:ggtts_app/live_benchmark_view.dart';

void main() {
  testWidgets('opens the exact selected saved benchmark row', (tester) async {
    final profile = LiveBenchmarkProfile.parse(
      File(liveBenchmarkProfileAsset).readAsStringSync(),
    );
    final reads = [
      const LiveRead(
        id: 'hk-015-a',
        size: 15,
        completed: true,
        attempt: 4,
        timingTraceJsonl: 'trace',
        timingSnapshot: {'read_id': 'native-read-71'},
      ),
      const LiveRead(
        id: 'hk-020-a',
        size: 20,
        completed: false,
        attempt: 5,
        timingTraceJsonl: 'other-trace',
        timingSnapshot: {'read_id': 'native-read-72'},
      ),
    ];
    final opened = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: LiveBenchmarkReadList(
            reads: reads,
            profile: profile,
            onOpen: (read) =>
                opened.add(read.timingSnapshot!['read_id'] as String),
          ),
        ),
      ),
    );

    expect(find.text('hk-015-a · attempt 4'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('benchmark-read-hk-015-a')),
        matching: find.textContaining('15 Unicode characters'),
      ),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('benchmark-read-hk-020-a')));
    expect(opened, ['native-read-72']);
  });
}
