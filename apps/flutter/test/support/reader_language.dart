import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/read_language.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';

import '../read_control_integration_test.dart' show Harness;
import 'model_languages.dart';

// The reader with a model of stated languages (#1391), and its language
// control, for the tests that read or export with it.

const languageControl = Key('read_language');

Map<String, Object?> modelStatement(
  Map<String, Object?> capabilities, [
  Map<String, Object?>? schema,
]) => {
  'stream_evidence': false,
  'schema': schema ?? readLanguageSchema,
  'capabilities': {
    ...capabilities,
    'stream_units': ['chunk'],
  },
};

PublishedModel _release(String id, {Map<String, Object?>? languages}) =>
    PublishedModel(
      id: id,
      title: id,
      description: '',
      engine: 'qwen3-tts',
      sizeBytes: 1,
      voices: 1,
      isDefault: id == 'hk-cantonese-1.7b',
      languages: ModelLanguages.parse(languages),
    );

final releases = [
  _release('hk-cantonese-1.7b', languages: releasedWithMandarin),
  _release('hk-cantonese-1.7b-q8', languages: releasedWithMandarin),
  _release('hk-cantonese-1.7b-v0.0.5', languages: released),
  _release('hk-cantonese-1.7b-v0.0.5-q8', languages: released),
  _release('hk-cantonese-0.6b', languages: released),
  _release('hk-cantonese-kitten-tq1', languages: speaksOne),
  _release('voxcpm2-2b-q4k', languages: speaksOne),
];

/// A model of the person's own, so nothing in the catalogue names its Chinese.
const ownModel = {
  'load': {'model': '/models/own.gguf'},
};

Text? textOf(WidgetTester tester, String key) {
  final found = find.byKey(Key(key));
  return found.evaluate().isEmpty ? null : tester.widget<Text>(found);
}

Future<void> openLanguages(WidgetTester tester) async {
  final field = find.descendant(
    of: find.byKey(languageControl),
    matching: find.byType(DropdownButton<String>),
  );
  await tester.ensureVisible(field);
  await tester.pump();
  await tester.tap(field);
  await tester.pumpAndSettle();
}

Future<void> pickLanguage(WidgetTester tester, String code) async {
  final item = find
      .descendant(
        of: find.byKey(Key('reading_language_$code')),
        matching: find.byType(Text),
      )
      .last;
  await tester.ensureVisible(item);
  await tester.pump();
  await tester.tap(item);
  await tester.pumpAndSettle();
}

Future<void> chooseLanguage(WidgetTester tester, String code) async {
  await openLanguages(tester);
  await pickLanguage(tester, code);
}

Future<void> press(WidgetTester tester, Finder button) async {
  await tester.ensureVisible(button);
  await tester.pump();
  await tester.tap(button);
  await tester.pump();
}

/// Long enough for a read that should not start to have started.
Future<void> settle(Harness harness) async {
  for (var i = 0; i < 8; i++) {
    await harness.tick();
  }
}

/// The page asks for its model again with [settings], as after a change on the
/// settings page.
Future<void> changeSettings(
  Harness harness,
  Map<String, Object?> settings,
) async {
  final tester = harness.tester;
  final open = find
      .byTooltip(
        lookupAppLocalizations(DisplayLanguage.english.locale).readerSettings,
      )
      .first;
  await tester.ensureVisible(open);
  await tester.tap(open);
  await tester.pumpAndSettle();
  harness.settings.value = settings;
  Navigator.of(tester.element(find.byType(SettingsPage))).pop(true);
  await tester.pumpAndSettle();
  await settle(harness);
}

class MemoryUi extends SettingsStore {
  MemoryUi(this.value) : super(File('unused'));
  Map<String, Object?> value;
  @override
  Future<Map<String, Object?>> load() async => Map.of(value);
  @override
  Future<void> save(Map<String, Object?> document) async =>
      value = Map.of(document);
}
