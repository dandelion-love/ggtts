import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/device_profile.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/verified_model_transfer.dart';

import 'support/reader_menu.dart';

// "Optimize for this device" is offered only where it can succeed, and a
// failure says why (#1301).

const libBuild = 'v1.0.2 abc1234';

Map<String, Object?> report(String profile, List<String> roles) => {
  'format': 'ggtts-profile/1',
  'ggtts_build': libBuild,
  'profile': profile,
  'picked_by': 'auto',
  'settings': <String, Object?>{},
  'facts': {'android': true},
  'files': [
    for (final role in roles)
      {'role': role, 'file': '$role.gguf', 'present': true, 'fetched': false},
  ],
};

PublishedModelFile file(
  String role, {
  bool optional = false,
  List<String>? codecRuntimes,
}) => PublishedModelFile(
  role: role,
  filename: '$role.gguf',
  url: Uri.parse('https://example.com/$role'),
  sizeBytes: 3,
  sha256: '0' * 64,
  licence: 'test',
  optional: optional,
  codecRuntimes: codecRuntimes,
);

PublishedModel model(
  String id,
  String engine,
  List<PublishedModelFile> files,
) => PublishedModel(
  id: id,
  title: id,
  description: '',
  engine: engine,
  sizeBytes: 3 * files.length,
  voices: 1,
  isDefault: false,
  files: files,
);

/// The three engines as the binding's catalog describes them: only
/// Qwen3-TTS lists a device-specific file, the codec's LiteRT export.
final qwen = model('qwen', 'qwen3-tts', [
  file('talker'),
  file('codec'),
  file('codec_litert', optional: true, codecRuntimes: ['litert-gpu']),
]);
final voxcpm = model('voxcpm2', 'voxcpm', [file('model'), file('vae')]);
final kitten = model('kitten2', 'kitten', [file('model')]);
final catalog = [qwen, voxcpm, kitten];

final gpuReport = report('android-gpu', ['talker', 'codec', 'codec_litert']);
final cpuReport = report('android-cpu', ['talker', 'codec']);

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
    dir = await Directory.systemTemp.createTemp('ggtts-optimize-offer-');
    kept = File('${dir.path}/device-profile.json');
  });
  tearDown(() => dir.delete(recursive: true));

  /// The reader on a shared-folder install (Android's published models) with
  /// `selected` chosen and the kept `profile`. `shared` stands in for the
  /// app's own install of the release's files.
  Future<void> pump(
    WidgetTester tester,
    PublishedModel selected, {
    Map<String, Object?>? profile,
    Future<Map<String, Object?>> Function(Map<String, Object?>, bool)? shared,
  }) async {
    if (profile != null) {
      await tester.runAsync(() => kept.writeAsString(jsonEncode(profile)));
    }
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {
            'load': {'model': selected.id, 'engine': selected.engine},
          },
          prepare: (_) async => {
            'schema': <String, Object?>{},
            'capabilities': {'family': selected.engine},
          },
          loadCatalogOverride: () async => catalog,
          deviceProfileFile: () async => kept,
          libraryBuildOverride: () => libBuild,
          sharedDocumentOverride: shared ?? (document, _) async => document,
        ),
      ),
    );
    await settle(tester);
  }

  group('AC1: offered only where the catalog has a file for this device', () {
    for (final (selected, offered) in [
      (qwen, true),
      (voxcpm, false),
      (kitten, false),
    ]) {
      testWidgets('${selected.engine} on android-gpu: offered $offered', (
        tester,
      ) async {
        await pump(tester, selected, profile: gpuReport);
        await showModelDetails(tester);
        expect(find.text('Device profile: android-gpu (auto)'), findsOneWidget);
        expect(
          find.byKey(const Key('optimize_for_device')),
          offered ? findsOneWidget : findsNothing,
        );
      });
    }

    testWidgets('qwen3-tts on android-cpu: nothing to set up, not offered', (
      tester,
    ) async {
      await pump(tester, qwen, profile: cpuReport);
      await showModelDetails(tester);
      expect(find.text('Device profile: android-cpu (auto)'), findsOneWidget);
      expect(find.byKey(const Key('optimize_for_device')), findsNothing);
    });

    testWidgets('qwen3-tts with no profile yet: offered', (tester) async {
      await pump(tester, qwen);
      expect(find.byKey(const Key('optimize_for_device')), findsOneWidget);
    });

    test('the rule reads the catalog, not the engine name', () {
      final load = <String, Object?>{};
      final gpu = DeviceProfile.fromReport(gpuReport)!;
      // A VoxCPM release that listed a LiteRT export would be offered; a
      // Qwen3-TTS one that listed none would not.
      final voxWithExport = model('v', 'voxcpm', [
        file('model'),
        file('codec_litert', optional: true),
      ]);
      final qwenWithout = model('q', 'qwen3-tts', [file('talker')]);
      expect(optimizeCanApply(voxWithExport, load, gpu), isTrue);
      expect(optimizeCanApply(qwenWithout, load, gpu), isFalse);
      // A load that names the ggml decoder cannot use the export.
      expect(optimizeCanApply(qwen, {'codec_runtime': 'ggml'}, gpu), isFalse);
      // Nor can one that brings its own.
      expect(
        optimizeCanApply(qwen, {'codec_litert': '/sdcard/mine.tflite'}, gpu),
        isFalse,
      );
      expect(optimizeCanApply(null, load, gpu), isFalse);
    });
  });

  group('AC2: a failure names its reason and keeps the details', () {
    for (final (name, error, note) in [
      (
        'a checksum mismatch',
        const FormatException(
          'Model does not match its pinned size and SHA-256',
        ),
        'Could not set up for this device: a downloaded file did not match the release. The install is unchanged.',
      ),
      (
        'an interrupted download',
        const ModelDownloadInterrupted(1000000, 228517136),
        'Could not set up for this device: a download failed. The install is unchanged.',
      ),
      (
        'a dropped connection',
        const SocketException('Connection reset by peer'),
        'Could not set up for this device: a download failed. The install is unchanged.',
      ),
    ]) {
      testWidgets(name, (tester) async {
        var calls = 0;
        await pump(
          tester,
          qwen,
          profile: gpuReport,
          shared: (document, offline) async {
            calls++;
            if (!offline) throw error;
            return document;
          },
        );
        await tester.ensureVisible(
          find.byKey(const Key('optimize_for_device')),
        );
        await tester.tap(find.byKey(const Key('optimize_for_device')));
        await settle(tester);
        expect(calls, 2);
        expect(
          tester.widget<Text>(find.byKey(const Key('optimize_note'))).data,
          note,
        );
        // The technical details stay one tap away.
        await tester.ensureVisible(find.text('Technical details'));
        await tester.tap(find.text('Technical details'));
        await tester.pumpAndSettle();
        expect(find.textContaining('$error'), findsWidgets);
      });
    }

    test('no file for this device', () {
      final cpu = DeviceProfile.fromReport(cpuReport)!;
      final note = optimizeNote(
        cpu,
        const [],
        deviceFile: optimizeCanApply(qwen, const {}, cpu),
      );
      expect(
        note,
        'Set up for android-cpu (auto); this release has no file for this device.',
      );
      // Where the release has one already installed, nothing was missing.
      final gpu = DeviceProfile.fromReport(gpuReport)!;
      expect(
        optimizeNote(
          gpu,
          const [],
          deviceFile: optimizeCanApply(qwen, const {}, gpu),
        ),
        'Set up for android-gpu (auto); nothing to fetch.',
      );
    });

    test('the reasons, from engine and platform text', () {
      expect(
        optimizeFailureOf(
          StateError(
            'codec_litert: sha256 mismatch: expected 00, got 11; the download from x was refused and removed',
          ),
        ),
        OptimizeFailure.checksum,
      );
      expect(
        optimizeFailureOf(
          Exception(
            'PlatformException(Model does not match its pinned size and SHA-256)',
          ),
        ),
        OptimizeFailure.checksum,
      );
      expect(
        optimizeFailureOf(const HttpException('503')),
        OptimizeFailure.download,
      );
      expect(
        optimizeFailureOf(StateError('no cache folder')),
        OptimizeFailure.other,
      );
      expect(optimizeFailureOf(null), OptimizeFailure.other);
    });

    test('every note has its own Hong Kong text', () {
      final hk = lookupAppLocalizations(
        const Locale.fromSubtags(
          languageCode: 'zh',
          scriptCode: 'Hant',
          countryCode: 'HK',
        ),
      );
      final gpu = DeviceProfile.fromReport(gpuReport)!;
      final notes = [
        optimizeNote(null, const []),
        optimizeNote(null, const [], error: const SocketException('x')),
        optimizeNote(null, const [], error: const FormatException('SHA-256')),
        optimizeNote(gpu, const [], deviceFile: false),
        optimizeNote(gpu, const []),
        optimizeNote(gpu, const ['codec_litert']),
      ];
      expect(notes.toSet(), hasLength(notes.length));
      for (final note in notes) {
        final shown = displayOptimizeNote(hk, note);
        expect(shown, isNot(note), reason: note);
        expect(
          RegExp('[A-Za-z]{4,}').hasMatch(
            shown
                .replaceAll('android-gpu', '')
                .replaceAll('auto', '')
                .replaceAll('codec_litert', ''),
          ),
          isFalse,
          reason: shown,
        );
      }
    });
  });
}
