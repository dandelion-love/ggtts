import 'dart:async';

import 'dart:io';

import 'package:ggtts_app/settings_store.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';

class MemoryAdaptiveSettings extends SettingsStore {
  MemoryAdaptiveSettings() : super(File('unused'));
  Map<String, Object?> value = {};
  bool failSave = false;
  Completer<void>? saveGate;
  final saveStarted = Completer<void>();
  @override
  Future<Map<String, Object?>> load() async => Map.of(value);
  @override
  Future<void> save(Map<String, Object?> document) async {
    if (!saveStarted.isCompleted) saveStarted.complete();
    if (saveGate != null) await saveGate!.future;
    if (failSave) throw StateError('planted save failure');
    value = Map.of(document);
  }
}

class FakePrepareCancellation implements PrepareCancellation {
  @override
  int get token => 1;
  int signals = 0;
  int closes = 0;
  @override
  void signal() {
    signals++;
  }

  @override
  void close() {
    closes++;
  }
}

void main() {
  testWidgets(
    'adaptive-only settings preserve prepared model and frame selection',
    (tester) async {
      final store = MemoryAdaptiveSettings();
      var prepares = 0;
      try {
        await tester.pumpWidget(
          MaterialApp(
            home: ReadPage(
              loadSettings: store.load,
              loadCatalogOverride: () async => [],
              openSettingsStore: () async => store,
              prepare: (_) async {
                prepares++;
                return {
                  'schema': {
                    'properties': {
                      'render': {
                        'properties': {'stream_unit': {}},
                      },
                    },
                  },
                  'capabilities': {
                    'stream_units': ['chunk', 'frame'],
                  },
                };
              },
            ),
          ),
        );
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
        await tester.tap(find.byKey(const Key('advanced_controls')));
        await tester.pumpAndSettle();
        final frame = find.byKey(const Key('frame_streaming'));
        await tester.ensureVisible(frame);
        await tester.tap(frame);
        await tester.pumpAndSettle();
        await tester.pumpAndSettle();
        expect(tester.widget<SwitchListTile>(frame).value, isTrue);
        await tester.tap(find.byIcon(Icons.settings));
        await tester.pumpAndSettle();
        final wait = find.byKey(const Key('adaptive_buffer_ms'));
        await tester.ensureVisible(wait);
        await tester.enterText(wait, '5000');
        await tester.ensureVisible(find.text('Save settings'));
        await tester.tap(find.text('Save settings'));
        await tester.pumpAndSettle();
        expect(prepares, 1);
        expect(tester.widget<SwitchListTile>(frame).value, isTrue);
        final saved = await tester.runAsync(store.load);
        expect((saved!['output'] as Map)['adaptive_buffer_ms'], 5000);
        await tester.tap(find.byIcon(Icons.settings));
        await tester.pumpAndSettle();
        final threads = find.byWidgetPredicate(
          (w) =>
              w is TextField &&
              w.decoration?.labelText == 'Threads (blank for default)',
        );
        await tester.ensureVisible(threads);
        await tester.enterText(threads, '4');
        await tester.ensureVisible(find.text('Save settings'));
        await tester.tap(find.text('Save settings'));
        await tester.pumpAndSettle();
        expect(prepares, 2);
      } finally {}
    },
  );
  testWidgets('pending stream choice save fences reading until commit', (
    tester,
  ) async {
    final store = MemoryAdaptiveSettings()..saveGate = Completer<void>();
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: store.load,
          openSettingsStore: () async => store,
          prepare: (_) async => {
            'schema': {
              'properties': {
                'render': {
                  'properties': {'stream_unit': {}},
                },
              },
            },
            'capabilities': {
              'stream_units': ['chunk', 'frame'],
            },
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
    await tester.tap(find.byKey(const Key('advanced_controls')));
    await tester.pumpAndSettle();
    final choice = find.byKey(const Key('frame_streaming'));
    await tester.ensureVisible(choice);
    await tester.tap(choice);
    await tester.pumpAndSettle();
    await tester.pump();
    await store.saveStarted.future;
    await tester.pump();
    expect(tester.widget<SwitchListTile>(choice).value, isFalse);
    expect(tester.widget<SwitchListTile>(choice).onChanged, isNull);
    expect(
      tester
          .widget<FilledButton>(find.widgetWithText(FilledButton, 'Speak'))
          .onPressed,
      isNull,
    );
    store.saveGate!.complete();
    await tester.pumpAndSettle();
    expect(tester.widget<SwitchListTile>(choice).value, isTrue);
    expect((store.value['render'] as Map)['stream_unit'], 'frame');
  });
  testWidgets('failed stream choice save keeps displayed and stored mode', (
    tester,
  ) async {
    final store = MemoryAdaptiveSettings()..failSave = true;
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: store.load,
          openSettingsStore: () async => store,
          prepare: (_) async => {
            'schema': {
              'properties': {
                'render': {
                  'properties': {'stream_unit': {}},
                },
              },
            },
            'capabilities': {
              'stream_units': ['chunk', 'frame'],
            },
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
    await tester.tap(find.byKey(const Key('advanced_controls')));
    await tester.pumpAndSettle();
    final choice = find.byKey(const Key('frame_streaming'));
    await tester.ensureVisible(choice);
    await tester.tap(choice);
    await tester.pumpAndSettle();
    await tester.pumpAndSettle();
    expect(tester.widget<SwitchListTile>(choice).value, isFalse);
    expect(
      find.textContaining('Could not save streaming choice'),
      findsOneWidget,
    );
    expect(store.value, isEmpty);
  });
}
