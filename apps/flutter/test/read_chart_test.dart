import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/playback_timeline.dart';
import 'package:ggtts_app/read_chart.dart';

ReadChartPainter _painter(WidgetTester tester, [String key = 'read_chart']) {
  final paint = tester.widget<CustomPaint>(
    find.descendant(
      of: find.byKey(Key(key)),
      matching: find.byKey(const Key('read_chart_canvas')),
    ),
  );
  return paint.painter! as ReadChartPainter;
}

void main() {
  testWidgets('a slow model load consumes none of the generation estimate', (
    tester,
  ) async {
    var clock = 0;
    var snap = const ReadChartSnapshot(deliveries: [], live: true);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: ReadChart(snapshot: () => snap, clockMs: () => clock),
        ),
      ),
    );
    clock = 20000;
    await tester.pump(const Duration(milliseconds: 100));
    expect(_painter(tester).nowMs, 20000);
    snap = const ReadChartSnapshot(
      deliveries: [],
      live: true,
      expectedPieces: 4,
      expectedEndMs: 9200,
      streamElapsedMs: 200,
    );
    clock += 200;
    await tester.pump(const Duration(milliseconds: 200));
    expect(_painter(tester).nowMs, 200);
    expect(_painter(tester).expectedEndMs, 9200);
    expect(find.textContaining('9.0 s left to generate'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
  });
  testWidgets('plan count and estimated generation end expire independently', (
    tester,
  ) async {
    var clock = 0;
    var snap = const ReadChartSnapshot(
      deliveries: [],
      live: true,
      expectedPieces: 4,
      expectedEndMs: 9000,
    );
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: ReadChart(snapshot: () => snap, clockMs: () => clock),
        ),
      ),
    );
    expect(find.textContaining('Piece 0 of 4'), findsOneWidget);
    expect(find.textContaining('9.0 s left to generate'), findsOneWidget);
    expect(_painter(tester).expectedEndMs, 9000);
    snap = const ReadChartSnapshot(
      deliveries: [DeliveryTiming(2000, 6000)],
      live: true,
      expectedPieces: 4,
    );
    clock += 60;
    await tester.pump(const Duration(milliseconds: 60));
    expect(find.textContaining('Piece 1 of 4'), findsOneWidget);
    expect(find.textContaining('left to generate'), findsNothing);
    expect(_painter(tester).expectedEndMs, isNull);
    await tester.pumpWidget(const SizedBox());
  });

  test('playback starts with the first piece and every gap is a wait', () {
    final m = ReadChartModel.of(const [
      DeliveryTiming(3000, 2000), // arrives 3 s, plays 3-5
      DeliveryTiming(1000, 4000), // arrives 4 s, plays 5-9
      DeliveryTiming(7000, 1000), // arrives 11 s: 2 s wait, plays 11-12
      DeliveryTiming(500, 1000, holdMs: 400), // arrives 11.5, hold 12-12.4
    ]);
    expect(m.pieces.map((p) => p.arrivalMs), [3000, 4000, 11000, 11500]);
    expect(m.pieces.map((p) => p.playStartMs), [3000, 5000, 11000, 12400]);
    expect(m.pieces.map((p) => p.waitMs), [0, 0, 2000, 0]);
    expect(m.pieces.map((p) => p.holdMs), [0, 0, 0, 400]);
    expect((m.waitMs, m.holdMs, m.playEndMs), (2000, 400, 13400));
    expect(m.generatedAt(4500), 6000);
    expect(m.playedAt(4500), 1500);
    expect(m.playedAt(10000), 6000); // stalled from 9 s
    expect(m.playedAt(11500), 6500);
    expect(m.arrivedAt(10000), 2);
    // A hold that the audio arrives late for: the wait is only the excess.
    final late = ReadChartModel.of(const [
      DeliveryTiming(1000, 1000),
      DeliveryTiming(2000, 1000, holdMs: 500),
    ]);
    expect(late.pieces.last.waitMs, 500);
    expect(late.pieces.last.holdMs, 500);
  });

  test('the status line names pieces, playback, waits and planned pauses', () {
    final m = ReadChartModel.of(const [
      DeliveryTiming(3000, 2000),
      DeliveryTiming(1000, 4000),
      DeliveryTiming(7000, 1000),
      DeliveryTiming(500, 1000, holdMs: 400),
    ]);
    expect(
      readChartStatus(
        m,
        4500,
        const ReadChartSnapshot(deliveries: [], live: true, expectedPieces: 6),
      ),
      'Piece 2 of 6 · 1.5 s of 6.0 s played · 4.5 s ready ahead · '
      '2.0 s waiting · 0.4 s planned pauses',
    );
    expect(
      readChartStatus(
        ReadChartModel.of(const []),
        2300,
        const ReadChartSnapshot(deliveries: [], live: true),
      ),
      'Waiting for first audio · 2.3 s',
    );
  });

  testWidgets(
    'the playhead and generation front move with the clock between pieces',
    (tester) async {
      var clock = 0;
      final deliveries = <DeliveryTiming>[const DeliveryTiming(2000, 6000)];
      ReadChartSnapshot snap() =>
          ReadChartSnapshot(deliveries: deliveries, live: true, partial: true);
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: ReadChart(snapshot: snap, clockMs: () => clock),
          ),
        ),
      );
      var p = _painter(tester);
      // Anchored on the first piece's arrival.
      expect((p.nowMs, p.playedMs, p.generatedMs), (2000, 0, 6000));
      // Every frame between piece events advances by exactly the clock step.
      var last = p;
      for (var i = 0; i < 30; i++) {
        clock += 50;
        await tester.pump(const Duration(milliseconds: 50));
        p = _painter(tester);
        expect(p.nowMs - last.nowMs, 50);
        expect(p.playedMs - last.playedMs, 50);
        last = p;
      }
      expect(p.nowMs, 3500);
      // A piece arrives at 3.5 s of model time (1.5 s wait): no jump, back or
      // forward, in the playhead or the clock.
      deliveries.add(const DeliveryTiming(1500, 3000));
      clock += 50;
      await tester.pump(const Duration(milliseconds: 50));
      p = _painter(tester);
      expect(p.nowMs, 3550);
      expect(p.playedMs - last.playedMs, 50);
      expect(p.generatedMs, 9000);
      // A piece whose model arrival is behind the clock (callback time is
      // left out of waits) never moves the clock back.
      deliveries.add(const DeliveryTiming(10, 1000));
      clock += 50;
      await tester.pump(const Duration(milliseconds: 50));
      p = _painter(tester);
      expect(p.nowMs, 3600);
      // Stopped: the clock freezes.
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: ReadChart(
              snapshot: () =>
                  ReadChartSnapshot(deliveries: deliveries, partial: true),
              clockMs: () => clock,
            ),
          ),
        ),
      );
      clock += 5000;
      await tester.pump(const Duration(seconds: 1));
      expect(_painter(tester).nowMs, 3600);
    },
  );

  testWidgets('a chart built empty anchors on the first piece', (tester) async {
    var clock = 0;
    final deliveries = <DeliveryTiming>[];
    ReadChartSnapshot snap() =>
        ReadChartSnapshot(deliveries: deliveries, live: true, partial: true);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: ReadChart(snapshot: snap, clockMs: () => clock),
        ),
      ),
    );
    // Seven seconds of model load and first wait, then the first piece: a 2 s
    // wait (the engine's time to first audio) and 6 s of audio.
    for (var i = 0; i < 7; i++) {
      clock += 1000;
      await tester.pump(const Duration(seconds: 1));
    }
    expect(find.text('Waiting for first audio · 7.0 s'), findsOneWidget);
    deliveries.add(const DeliveryTiming(2000, 6000));
    await tester.pump(const Duration(milliseconds: 16));
    final p = _painter(tester);
    expect((p.nowMs, p.playedMs, p.generatedMs), (2000, 0, 6000));
    expect(
      find.text('1 piece · 0.0 s of 6.0 s played · 6.0 s ready ahead'),
      findsOneWidget,
    );
  });

  testWidgets('the playhead never moves back when the read finishes', (
    tester,
  ) async {
    var clock = 0;
    var live = true;
    const deliveries = [DeliveryTiming(2000, 3000), DeliveryTiming(500, 1000)];
    ReadChartSnapshot snap() =>
        ReadChartSnapshot(deliveries: deliveries, live: live, partial: live);
    Widget chart() => MaterialApp(
      home: Scaffold(
        body: ReadChart(snapshot: snap, clockMs: () => clock),
      ),
    );
    await tester.pumpWidget(chart());
    // Anchored at the last arrival (2.5 s); playback of 4 s ends at 6 s, and
    // the read reports done a little later.
    for (var i = 0; i < 50; i++) {
      clock += 100;
      await tester.pump(const Duration(milliseconds: 100));
    }
    final before = _painter(tester).nowMs;
    expect(before, 7500);
    live = false;
    await tester.pumpWidget(chart());
    final after = _painter(tester);
    expect(after.nowMs, greaterThanOrEqualTo(before));
    expect(after.playedMs, 4000);
  });

  testWidgets('a finished read shows its whole course', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: ReadChart(
            snapshot: () => const ReadChartSnapshot(
              deliveries: [
                DeliveryTiming(2000, 6000),
                DeliveryTiming(1000, 3000),
              ],
            ),
          ),
        ),
      ),
    );
    final p = _painter(tester);
    expect((p.nowMs, p.playedMs, p.generatedMs), (11000, 9000, 9000));
    expect(find.text('2 pieces · 9.0 s of 9.0 s played'), findsOneWidget);
  });

  testWidgets('a 60-piece read fits without scrolling and opens full screen', (
    tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(360, 740));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    final deliveries = [
      for (var i = 0; i < 64; i++)
        DeliveryTiming(i == 0 ? 3000 : 900, 1000, holdMs: i % 8 == 7 ? 300 : 0),
    ];
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Padding(
            padding: const EdgeInsets.all(16),
            child: ReadChart(
              snapshot: () => ReadChartSnapshot(deliveries: deliveries),
            ),
          ),
        ),
      ),
    );
    // Every piece is on the canvas: the axis spans the whole read, and the
    // canvas is no wider than the screen.
    final p = _painter(tester);
    expect(p.model.pieces, hasLength(64));
    expect(p.nowMs, greaterThanOrEqualTo(p.model.playEndMs));
    final size = tester.getSize(find.byKey(const Key('read_chart_canvas')));
    expect(size.width, lessThanOrEqualTo(360));
    expect(find.byType(Scrollable), findsNothing);
    expect(tester.takeException(), isNull);
    // Full screen, with every piece listed and the legend.
    await tester.tap(find.byKey(const Key('read_chart_open')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('read_chart_full')), findsOneWidget);
    expect(find.text('Planned pause'), findsOneWidget);
    expect(find.text('Waiting for audio'), findsOneWidget);
    expect(_painter(tester, 'read_chart_full').model.pieces, hasLength(64));
    await tester.scrollUntilVisible(
      find.textContaining('64: arrived'),
      200,
      scrollable: find.descendant(
        of: find.byKey(const Key('read_chart_pieces')),
        matching: find.byType(Scrollable),
      ),
    );
    expect(find.textContaining('64: arrived'), findsOneWidget);
    expect(find.textContaining('0.3 s planned pause'), findsWidgets);
    expect(tester.takeException(), isNull);
  });

  testWidgets('dark theme and large text render without overflow', (
    tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(320, 600));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(
      MaterialApp(
        theme: ThemeData(brightness: Brightness.dark),
        home: Scaffold(
          body: MediaQuery(
            data: const MediaQueryData(textScaler: TextScaler.linear(1.6)),
            child: ReadChart(
              snapshot: () => const ReadChartSnapshot(
                deliveries: [
                  DeliveryTiming(3000, 2000),
                  DeliveryTiming(4000, 2000, holdMs: 300),
                ],
              ),
            ),
          ),
        ),
      ),
    );
    expect(tester.takeException(), isNull);
  });

  testWidgets('theme switch repaints the live chart and keeps pause labels', (
    tester,
  ) async {
    var brightness = Brightness.light;
    var clock = 0;
    final deliveries = <DeliveryTiming>[
      const DeliveryTiming(1000, 1000),
      const DeliveryTiming(2500, 1000, holdMs: 500),
    ];
    Widget app() => MaterialApp(
      theme: ThemeData(colorSchemeSeed: Colors.teal, brightness: brightness),
      home: Scaffold(
        body: ReadChart(
          snapshot: () => ReadChartSnapshot(
            deliveries: deliveries,
            live: true,
            partial: true,
          ),
          clockMs: () => clock,
        ),
      ),
    );
    await tester.pumpWidget(app());
    final before = _painter(tester);
    brightness = Brightness.dark;
    clock += 100;
    await tester.pumpWidget(app());
    await tester.pump(const Duration(milliseconds: 300));
    final after = _painter(tester);
    expect(after.colors.played, isNot(before.colors.played));
    expect(after.shouldRepaint(before), isTrue);
    expect(after.nowMs, greaterThanOrEqualTo(before.nowMs));
    expect(find.textContaining('waiting'), findsOneWidget);
    expect(find.textContaining('planned pauses'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
