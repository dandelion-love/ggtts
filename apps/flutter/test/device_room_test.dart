import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/device_room.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/l10n/app_localizations_en.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('ggtts/device_room.test');
  const room = DeviceRoom(channel: channel);
  final tree = Uri.parse(
    'content://com.android.externalstorage.documents/tree/primary%3AModels',
  );
  void answer(Future<Object?> Function(MethodCall call)? handler) =>
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(channel, handler);
  tearDown(() => answer(null));

  test('asks the platform for the folder\'s free space and the available '
      'memory', () async {
    final calls = <MethodCall>[];
    answer((call) async {
      calls.add(call);
      return call.method == 'freeStorage' ? 7000000000 : 3000000000;
    });
    expect(await room.freeStorage(tree), 7000000000);
    expect(await room.availableMemory(), 3000000000);
    expect(calls.map((c) => c.method), ['freeStorage', 'availableMemory']);
    expect(calls.first.arguments, {'tree': tree.toString()});
  });

  test('a platform that cannot say answers null, never a figure', () async {
    // No handler at all: a platform without the channel.
    expect(await room.freeStorage(tree), isNull);
    expect(await room.availableMemory(), isNull);
    for (final reply in <Object?>[null, -1, 'much', 1.5]) {
      answer((_) async => reply);
      expect(await room.freeStorage(tree), isNull, reason: '$reply');
      expect(await room.availableMemory(), isNull, reason: '$reply');
    }
    answer((_) async => throw PlatformException(code: 'unavailable'));
    expect(await room.freeStorage(tree), isNull);
    expect(await room.availableMemory(), isNull);
  });

  test('a need rounds up and a free figure rounds down', () {
    expect(neededGb(1517531200), '1.52');
    expect(neededGb(1510000001), '1.52');
    expect(freeGb(1519999999), '1.51');
    expect(freeGb(0), '0.00');
  });

  test('the storage refusal names both figures in each display language', () {
    const refusal = ModelStorageTooSmall(1517531200, 804000000);
    expect(
      refusal.message,
      'Not enough free storage for this model: it needs 1.52 GB and 0.80 GB '
      'is free.',
    );
    final english = roomMessage(AppLocalizationsEn(), refusal.message)!;
    expect(english, contains('1.52 GB'));
    expect(english, contains('0.80 GB'));
    final hongKong = roomMessage(
      lookupAppLocalizations(
        const Locale.fromSubtags(
          languageCode: 'zh',
          scriptCode: 'Hant',
          countryCode: 'HK',
        ),
      ),
      refusal.message,
    )!;
    expect(hongKong, contains('1.52 GB'));
    expect(hongKong, contains('0.80 GB'));
    expect(hongKong, isNot(english));
    expect(roomMessage(AppLocalizationsEn(), 'Model ready.'), isNull);
  });

  group('before a load', () {
    Future<(bool, RoomCheck)> check(
      int? needed,
      int? available, {
      bool answer = true,
      List<(int, int)>? warned,
    }) => memoryAllows(
      neededBytes: needed,
      available: () async => available,
      warn: (n, a) async {
        warned?.add((n, a));
        return answer;
      },
    );

    test('enough memory passes without a warning', () async {
      final warned = <(int, int)>[];
      expect(await check(100, 100, warned: warned), (true, RoomCheck.passed));
      expect(warned, isEmpty);
    });

    test('too little memory warns with both figures and the reader decides, '
        'either way', () async {
      final warned = <(int, int)>[];
      expect(await check(100, 99, warned: warned), (true, RoomCheck.passed));
      expect(await check(100, 99, answer: false, warned: warned), (
        false,
        RoomCheck.passed,
      ));
      expect(warned, [(100, 99), (100, 99)]);
    });

    test('memory the platform cannot state, or a release that states no '
        'need, goes on and says which', () async {
      final warned = <(int, int)>[];
      expect(await check(100, null, warned: warned), (true, RoomCheck.skipped));
      expect(await check(null, 1, warned: warned), (true, RoomCheck.notNeeded));
      expect(warned, isEmpty);
    });
  });

  for (final (locale, title, go) in [
    (const Locale('en'), 'Low memory', 'Load anyway'),
    (
      const Locale.fromSubtags(
        languageCode: 'zh',
        scriptCode: 'Hant',
        countryCode: 'HK',
      ),
      '記憶體不足',
      '仍然載入',
    ),
  ]) {
    testWidgets('the low-memory warning shows both figures and lets the '
        'reader go on or stop ($locale)', (tester) async {
      final answers = <bool>[];
      await tester.pumpWidget(
        MaterialApp(
          locale: locale,
          localizationsDelegates: [
            AppLocalizations.delegate,
            ...GlobalMaterialLocalizations.delegates,
          ],
          supportedLocales: AppLocalizations.supportedLocales,
          home: Builder(
            builder: (context) => TextButton(
              onPressed: () async => answers.add(
                await confirmLowMemory(
                  context,
                  neededBytes: 1601155072,
                  availableBytes: 912000000,
                ),
              ),
              child: const Text('load'),
            ),
          ),
        ),
      );
      await tester.tap(find.text('load'));
      await tester.pumpAndSettle();
      expect(find.text(title), findsOneWidget);
      expect(find.textContaining('1.61 GB'), findsOneWidget);
      expect(find.textContaining('0.91 GB'), findsOneWidget);
      await tester.tap(find.text(go));
      await tester.pumpAndSettle();
      expect(find.text(title), findsNothing);

      await tester.tap(find.text('load'));
      await tester.pumpAndSettle();
      await tester.tap(
        find
            .descendant(
              of: find.byType(AlertDialog),
              matching: find.byType(TextButton),
            )
            .first,
      );
      await tester.pumpAndSettle();
      // Dismissed without an answer counts as stopping.
      await tester.tap(find.text('load'));
      await tester.pumpAndSettle();
      await tester.tapAt(const Offset(5, 5));
      await tester.pumpAndSettle();
      expect(answers, [true, false, false]);
    });
  }
}
