import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/reader_ui_preferences.dart';
import 'package:ggtts_app/settings_store.dart';

class _FailingStore extends SettingsStore {
  _FailingStore(super.file);
  int failures = 1;

  @override
  Future<void> save(Map<String, Object?> document) async {
    if (failures > 0) {
      failures--;
      throw const FileSystemException('planted write failure');
    }
    await super.save(document);
  }
}

void main() {
  late Directory dir;
  late File file;

  setUp(() {
    dir = Directory.systemTemp.createTempSync('ggtts-reader-ui-');
    file = File('${dir.path}/reader-ui.json');
  });
  tearDown(() => dir.deleteSync(recursive: true));

  Map<String, Object?> stored() =>
      (jsonDecode(file.readAsStringSync()) as Map).cast();

  test('a write merges into a file written before the player choice', () async {
    file.writeAsStringSync('{"display_language":"zh-HK"}');
    final ui = ReaderUiPreferences(() async => SettingsStore(file));
    await ui.update({'player_collapsed': true});
    expect(stored(), {'display_language': 'zh-HK', 'player_collapsed': true});
  });

  test('a corrupt file is replaced by one holding the write', () async {
    file.writeAsStringSync('{not json');
    final ui = ReaderUiPreferences(() async => SettingsStore(file));
    await ui.update({'player_collapsed': true});
    expect(stored(), {'player_collapsed': true});
  });

  test('two quick writes both land, in the order asked', () async {
    final ui = ReaderUiPreferences(() async => SettingsStore(file));
    final first = ui.update({
      'display_language': 'en',
      'player_collapsed': true,
    });
    final second = ui.update({'player_collapsed': false});
    await Future.wait([first, second]);
    await ui.settled;
    expect(stored(), {'display_language': 'en', 'player_collapsed': false});
  });

  test(
    'a failed write reports its error and the next write still runs',
    () async {
      final store = _FailingStore(file);
      final ui = ReaderUiPreferences(() async => store);
      await expectLater(
        ui.update({'player_collapsed': true}),
        throwsA(isA<FileSystemException>()),
      );
      await ui.settled;
      await ui.update({'display_language': 'en'});
      expect(stored(), {'display_language': 'en'});
    },
  );
}
