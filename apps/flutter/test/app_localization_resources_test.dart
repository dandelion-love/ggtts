import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

void main() {
  test('every English app message has a nonempty Hong Kong translation', () {
    Map<String, Object?> messages(String locale) =>
        (jsonDecode(File('lib/l10n/app_$locale.arb').readAsStringSync()) as Map)
            .cast<String, Object?>();
    final english = messages('en');
    final hongKong = messages('zh_Hant_HK');
    final keys = english.keys.where((key) => !key.startsWith('@')).toSet();
    expect(hongKong.keys.where((key) => !key.startsWith('@')).toSet(), keys);
    for (final key in keys) {
      final translation = hongKong[key];
      expect(translation, isA<String>(), reason: key);
      expect((translation as String).trim(), isNotEmpty, reason: key);
      final metadata = english['@$key'] as Map?;
      final placeholders = (metadata?['placeholders'] as Map?)?.keys ?? [];
      for (final name in placeholders) {
        expect(
          translation,
          matches(RegExp(r'\{' + RegExp.escape(name as String) + r'[,}]')),
          reason: '$key must preserve {$name}',
        );
      }
    }
  });

  test('#1563: voice cloning says voice, and names no encoder or build', () {
    for (final (locale, words) in [
      ('en', RegExp('reference|encoder|build|Qwen', caseSensitive: false)),
      ('zh_Hant_HK', RegExp('參考|編碼器|Qwen')),
    ]) {
      final messages =
          jsonDecode(File('lib/l10n/app_$locale.arb').readAsStringSync())
              as Map<String, Object?>;
      for (final MapEntry(:key, :value) in messages.entries) {
        if (key.startsWith('reference')) {
          expect(value, isNot(matches(words)), reason: '$locale $key');
        }
      }
    }
  });
}
