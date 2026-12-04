import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/shared_engine_session.dart';

class DieAfterLoadApi extends GgttsModelApi {
  DieAfterLoadApi() : super(Ggtts(openGgtts()));
  @override
  int load(
    Map<String, Object?> document,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) {
    super.load(document, notice, token, withProgress: withProgress);
    Isolate.exit();
  }
}

void _dieAfterLoad(SendPort startup) =>
    residentEngineWorker(startup, makeApi: DieAfterLoadApi.new);

void main() {
  setUp(ResidentWorkerClient.resetFenceForTesting);
  tearDown(ResidentWorkerClient.resetFenceForTesting);
  final enabled =
      Platform.environment['GGTTS_SESSION_FIXTURE'] == '1' &&
      Platform.environment['GGTTS_LIB'] != null;
  test('worker death after native load refuses another model load', () async {
    final worker = ResidentWorkerClient(entry: _dieAfterLoad);
    final reply = ReceivePort();
    await worker.send({
      'op': 'prepare',
      'document': {'load': {}},
      'token': null,
    }, reply.sendPort);
    Future<Map> waitForDeath() async {
      await for (final dynamic message in reply) {
        if (message is Map && message['stopCheck'] is SendPort) {
          (message['stopCheck'] as SendPort).send(false);
        } else if (message is Map && message['error'] != null) {
          return message;
        }
      }
      throw StateError('worker closed without reporting death');
    }

    final error = await waitForDeath().timeout(const Duration(seconds: 5));
    expect(error['error'], contains('Restart the app'));
    worker.forget(reply.sendPort);
    reply.close();
    final retry = ReceivePort();
    await expectLater(
      worker.send({'op': 'prepare'}, retry.sendPort),
      throwsA(
        isA<StateError>().having(
          (e) => e.toString(),
          'message',
          contains('Restart the app'),
        ),
      ),
    );
    retry.close();
    final remounted = ResidentWorkerClient(entry: _dieAfterLoad);
    final remountedReply = ReceivePort();
    await expectLater(
      remounted.send({'op': 'prepare'}, remountedReply.sendPort),
      throwsA(
        isA<StateError>().having(
          (e) => e.toString(),
          'message',
          contains('Restart the app'),
        ),
      ),
    );
    remountedReply.close();
    await expectLater(worker.close(), throwsStateError);
  }, skip: enabled ? false : 'Requires the compiled native fixture');
}
