// The device driver reads English captions and RTF lines. Keep the driver
// independent of saved display preferences without changing those preferences.
import 'dart:io';

import 'package:ggtts_app/settings_store.dart';

Future<SettingsStore> flowDisplaySettings() async => _EnglishFlowStore();

class _EnglishFlowStore extends SettingsStore {
  _EnglishFlowStore() : super(File('unused-flow-language'));

  @override
  Future<Map<String, Object?>> load() async => {'display_language': 'en'};

  @override
  Future<void> save(Map<String, Object?> document) async {
    throw UnsupportedError('Device benchmark display language is fixed.');
  }
}
