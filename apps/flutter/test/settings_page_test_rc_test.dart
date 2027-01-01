import 'dart:io';
import 'dart:async';
import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:ggtts_app/read_options.dart';

import 'support/reader_menu.dart';

class FakeStore extends SettingsStore {
  FakeStore() : super(File('/unused'));
  Map<String, Object?> document = {};
  @override
  Future<Map<String, Object?>> load() async => document;
  @override
  Future<void> save(Map<String, Object?> value) async {
    validateSettings(value);
    document = value;
  }
}

class DelayedStore extends FakeStore {
  final gate = Completer<void>();
  @override
  Future<void> save(Map<String, Object?> value) async {
    await gate.future;
    await super.save(value);
  }
}

class ObservedStore extends FakeStore {
  Map<String, Object?>? submitted;
  final checkedPaths = <String>[];
  @override
  Future<void> save(Map<String, Object?> value) async {
    submitted = value;
    validateSettings(value);
    await validateReadableFiles(
      value,
      checkFile: (path) async {
        checkedPaths.add(path);
        if (path == '/missing.gguf') {
          throw const FileSystemException('missing');
        }
      },
    );
    document = value;
  }
}

void main() {
  testWidgets(
    'adaptive wait is explicit, saved and preserves other output settings',
    (tester) async {
      final store = FakeStore();
      store.document = {
        'output': {'stream': 'raw'},
      };
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(store: store, loadModels: () async => []),
        ),
      );
      await tester.pumpAndSettle();
      final field = find.byKey(const Key('adaptive_buffer_ms'));
      expect(tester.widget<TextField>(field).controller!.text, isEmpty);
      await openAdvancedSettings(tester);
      await tester.ensureVisible(field);
      await tester.enterText(field, '5000');
      await tester.ensureVisible(find.text('Save settings'));
      await tester.tap(find.text('Save settings'));
      await tester.pumpAndSettle();
      expect(store.document['output'], {
        'stream': 'raw',
        'adaptive_buffer_ms': 5000,
      });
    },
  );

  testWidgets(
    'adaptive wait refuses invalid or conflicting settings without saving',
    (tester) async {
      final store = FakeStore();
      store.document = {
        'output': {'playback_prebuffer_ms': 100},
      };
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(store: store, loadModels: () async => []),
        ),
      );
      await tester.pumpAndSettle();
      final field = find.byKey(const Key('adaptive_buffer_ms'));
      await openAdvancedSettings(tester);
      await tester.ensureVisible(field);
      await tester.enterText(field, '20001');
      await tester.ensureVisible(find.text('Save settings'));
      await tester.tap(find.text('Save settings'));
      await tester.pumpAndSettle();
      expect(
        find.textContaining('whole number from 0 to 20000'),
        findsOneWidget,
      );
      expect(store.document['output'], {'playback_prebuffer_ms': 100});
      await openAdvancedSettings(tester);
      await tester.ensureVisible(field);
      await tester.enterText(field, '5000');
      await tester.ensureVisible(find.text('Save settings'));
      await tester.tap(find.text('Save settings'));
      await tester.pumpAndSettle();
      expect(find.textContaining('cannot be combined'), findsOneWidget);
      expect(store.document['output'], {'playback_prebuffer_ms': 100});
    },
  );
}
