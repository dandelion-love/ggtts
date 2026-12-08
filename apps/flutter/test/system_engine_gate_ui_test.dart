import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/system_engine.dart';

/// Android's text-to-speech side, answering the read gate as a test sets it.
class _GateEngine extends SystemEngine {
  _GateEngine({required this.open}) : super(android: false);
  bool open;
  final calls = <String>[];
  @override
  Future<bool> readStarted() async {
    calls.add('readStarted');
    return open;
  }

  @override
  Future<void> readEnded() async => calls.add('readEnded');
}

void main() {
  testWidgets('a model load waits its turn while Android text-to-speech reads '
      'with ggtts, so no second model loads beside it', (tester) async {
    final engine = _GateEngine(open: false);
    var loads = 0;
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: () async => {},
          systemEngine: engine,
          prepare: (_) async {
            loads++;
            return {
              'schema': <String, Object?>{},
              'capabilities': <String, Object?>{},
            };
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(loads, 0);
    expect(engine.calls, ['readStarted']);
    expect(
      find.textContaining("Android's text-to-speech is reading with ggtts"),
      findsOneWidget,
    );
  });

  testWidgets('a model load takes the read turn and gives it back', (
    tester,
  ) async {
    final engine = _GateEngine(open: true);
    var loads = 0;
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: () async => {},
          systemEngine: engine,
          prepare: (_) async {
            loads++;
            expect(engine.calls, ['readStarted']);
            return {
              'schema': <String, Object?>{},
              'capabilities': <String, Object?>{},
            };
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(loads, 1);
    expect(engine.calls, ['readStarted', 'readEnded']);
  });
}
