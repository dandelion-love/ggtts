import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/read_options.dart';
import 'package:ggtts_app/resident_model.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';

import 'support/reader_menu.dart';

class FakeStore extends SettingsStore {
  FakeStore([Map<String, Object?>? document])
    : document = document ?? {},
      super(File('/unused'));
  Map<String, Object?> document;
  @override
  Future<Map<String, Object?>> load() async => document;
  @override
  Future<void> save(Map<String, Object?> value) async {
    validateSettings(value);
    document = value;
  }
}

Future<List<PublishedModel>> noModels() async => const [];

/// The render section of an options schema, as the engine lists it.
Map<String, Object?> schemaWith(List<String> schedulers) => {
  'properties': {
    'render': {
      'properties': {
        'scheduler': {'enum': schedulers},
      },
    },
  },
};

Future<void> pumpSettings(
  WidgetTester tester,
  FakeStore store,
  List<String> schedulers,
) async {
  await tester.pumpWidget(
    MaterialApp(
      home: SettingsPage(
        loadModels: noModels,
        store: store,
        schedulers: schedulers,
      ),
    ),
  );
  await tester.pumpAndSettle();
}

Finder get schedulerField => find.byKey(const Key('scheduler'));

void main() {
  test('the choices are the schema\'s schedulers, auto as the default', () {
    final listed = schedulersOf(
      schemaWith(['auto', 'sequential', 'overlapped', 'batched']),
    );
    expect(listed, ['sequential', 'overlapped', 'batched']);
    expect(schedulerChoices(listed, null), [
      'fastest',
      'sequential',
      'overlapped',
      'batched',
    ]);
    // A scheduler the engine adds later appears with no app change.
    expect(schedulersOf(schemaWith(['auto', 'sequential', 'later'])), [
      'sequential',
      'later',
    ]);
    // Before a model is prepared: only the default and the saved choice.
    expect(schedulersOf(null), isEmpty);
    expect(schedulersOf({'properties': {}}), isEmpty);
    expect(schedulerChoices(const [], 'batched'), ['fastest', 'batched']);
  });

  test('withScheduler sets or drops render.scheduler and keeps the rest', () {
    final saved = <String, Object?>{
      'load': {'threads': 4},
      'render': {'stream_unit': 'frame'},
    };
    final set = withScheduler(saved, 'batched');
    expect(set['render'], {'stream_unit': 'frame', 'scheduler': 'batched'});
    expect(set['load'], {'threads': 4});
    // The caller's map is not changed.
    expect(saved['render'], {'stream_unit': 'frame'});
    expect(withScheduler(set, null)['render'], {'stream_unit': 'frame'});
    // auto is the unset default, never saved; an empty render map is dropped.
    expect(
      withScheduler({
        'render': {'scheduler': 'batched'},
      }, 'auto').containsKey('render'),
      isFalse,
    );
  });

  test('a saved scheduler reaches the read, and never the load', () {
    final saved = withScheduler({}, 'batched');
    expect(
      (renderOptions(saved: saved)['render'] as Map)['scheduler'],
      'batched',
    );
    // In the load it would load the model again at a change (#1563).
    expect(
      composeLoadDocument(saved, '/cache'),
      composeLoadDocument(const {}, '/cache'),
    );
    // Unset sends nothing, so the engine's auto decides.
    expect(
      (renderOptions(saved: const {})['render'] as Map).containsKey(
        'scheduler',
      ),
      isFalse,
    );
  });

  test('two reads with different schedulers keep the same model', () async {
    var loads = 0;
    final resident = ResidentModel<Object>(
      load: (_) {
        loads++;
        return Object();
      },
      release: (_) {},
    );
    final models = <Object>[];
    for (final scheduler in ['sequential', 'batched', null]) {
      await resident.use(
        composeLoadDocument(
          withScheduler({
            'load': {'threads': 4},
          }, scheduler),
          '/cache',
        ),
        models.add,
      );
    }
    expect(loads, 1);
    expect(models.toSet(), hasLength(1));
    await resident.close();
  });

  test('a refused scheduler names the option and the way back', () {
    final refused = GgttsException(
      2,
      'batched needs an engine that draws several chunks at once',
      key: 'render.scheduler',
    );
    expect(isSchedulerRefusal(refused), isTrue);
    final message = readFailureMessage(
      refused,
      restartRequired: false,
      hasBook: false,
    );
    expect(message, contains('render.scheduler'));
    expect(message, contains('batched needs an engine'));
    expect(message, contains('Fastest available'));
    // Any other refusal keeps the generic read message.
    expect(
      isSchedulerRefusal(
        GgttsException(2, 'bad unit', key: 'render.stream_unit'),
      ),
      isFalse,
    );
    expect(isSchedulerRefusal(StateError('x')), isFalse);
  });

  testWidgets('settings save the chosen scheduler into render', (tester) async {
    final store = FakeStore({
      'render': {'stream_unit': 'frame'},
    });
    await pumpSettings(tester, store, ['sequential', 'overlapped', 'batched']);
    await openAdvancedSettings(tester);
    await tester.ensureVisible(schedulerField);
    final field = tester.widget<DropdownButtonFormField<String>>(
      schedulerField,
    );
    expect(field.decoration.labelText, 'Scheduler');
    await tester.tap(schedulerField);
    await tester.pumpAndSettle();
    await tester.tap(find.text('batched').last);
    await tester.pumpAndSettle();
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect(store.document['render'], {
      'stream_unit': 'frame',
      'scheduler': 'batched',
    });
  });

  testWidgets('choosing the default removes a saved scheduler', (tester) async {
    final store = FakeStore({
      'render': {'scheduler': 'batched'},
    });
    await pumpSettings(tester, store, ['sequential', 'overlapped', 'batched']);
    await openAdvancedSettings(tester);
    await tester.ensureVisible(schedulerField);
    await tester.tap(schedulerField);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Fastest available (default)').last);
    await tester.pumpAndSettle();
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect(store.document.containsKey('render'), isFalse);
  });
}
