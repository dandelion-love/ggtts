import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';

/// A configure report (`ggtts-profile/1`) as ggtts_configure returns it.
Map<String, Object?> report(String profile, {bool fetched = false}) => {
  'format': 'ggtts-profile/1',
  'profile': profile,
  'picked_by': 'auto',
  'settings': <String, Object?>{},
  'facts': <String, Object?>{},
  'files': [
    {'role': 'talker', 'present': true, 'fetched': fetched},
    {'role': 'codec', 'present': true, 'fetched': false},
  ],
};

/// Lets real file I/O and the prepare finish: the app shows a spinner while it
/// prepares, so pumpAndSettle would never return.
Future<void> settle(WidgetTester tester) async {
  for (var i = 0; i < 20; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 20)),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late Directory dir;
  late File kept;
  setUp(() async {
    dir = await Directory.systemTemp.createTemp('ggtts-profile-ui-');
    kept = File('${dir.path}/device-profile.json');
  });
  tearDown(() => dir.delete(recursive: true));

  Future<List<Map<String, Object?>>> pump(
    WidgetTester tester,
    Future<Map<String, Object?>> Function(Map<String, Object?>) configure,
  ) async {
    final calls = <Map<String, Object?>>[];
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: () async => {
            'load': {'device': 'cpu'},
          },
          prepare: (_) async => {
            'schema': <String, Object?>{},
            'capabilities': <String, Object?>{},
          },
          deviceProfileFile: () async => kept,
          configureOverride: (doc) {
            calls.add(doc);
            return configure(doc);
          },
        ),
      ),
    );
    await settle(tester);
    return calls;
  }

  testWidgets('the kept profile shows from the start, with no configure', (
    tester,
  ) async {
    await tester.runAsync(
      () => kept.writeAsString(jsonEncode(report('desktop-cpu'))),
    );
    final calls = await pump(tester, (_) async => report('desktop-cuda'));
    expect(find.text('Device profile: desktop-cpu (auto)'), findsOneWidget);
    expect(calls, isEmpty);
  });

  testWidgets(
    'optimize configures with the load, keeps the report and says what it fetched',
    (tester) async {
      final calls = await pump(
        tester,
        (_) async => report('desktop-cpu', fetched: true),
      );
      expect(find.text('Device profile: not set up'), findsOneWidget);
      await tester.ensureVisible(find.byKey(const Key('optimize_for_device')));
      await tester.tap(find.byKey(const Key('optimize_for_device')));
      await settle(tester);
      expect(calls, hasLength(1));
      final load = calls.single['load'] as Map;
      expect(load['device'], 'cpu');
      expect(load['offline'], isFalse);
      expect(find.text('Device profile: desktop-cpu (auto)'), findsOneWidget);
      expect(
        find.text('Set up for desktop-cpu (auto); fetched talker.'),
        findsOneWidget,
      );
      final saved = await tester.runAsync(() => kept.readAsString());
      expect(jsonDecode(saved!)['profile'], 'desktop-cpu');
    },
  );

  testWidgets('a configure failure is said, never silent', (tester) async {
    await pump(tester, (_) async => throw StateError('no cache folder'));
    await tester.ensureVisible(find.byKey(const Key('optimize_for_device')));
    await tester.tap(find.byKey(const Key('optimize_for_device')));
    await settle(tester);
    expect(find.byKey(const Key('configure_error')), findsOneWidget);
    expect(find.textContaining('no cache folder'), findsOneWidget);
    expect(find.byKey(const Key('optimize_note')), findsOneWidget);
    expect(find.textContaining('Could not set up'), findsOneWidget);
  });
}
