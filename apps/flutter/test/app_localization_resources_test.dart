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
}
