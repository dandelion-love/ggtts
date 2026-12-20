import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/verified_model_transfer.dart';

class _Transaction implements ModelWriteTransaction {
  final bytes = <int>[];
  List<int> published = [9];
  bool committed = false;
  bool aborted = false;
  bool failWrite = false;
  bool failAbort = false;
  Completer<void>? writeStarted;
  Completer<void>? writeRelease;
  @override
  Future<void> write(Uint8List data) async {
    if (failWrite) throw StateError('write failed');
    writeStarted?.complete();
    if (writeRelease != null) await writeRelease!.future;
    bytes.addAll(data);
  }

  @override
  Future<Uri> commit() async {
    committed = true;
    published = List.of(bytes);
    return Uri.parse('content://example/verified');
  }

  @override
  Future<void> abort() async {
    aborted = true;
    if (failAbort) throw StateError('cleanup failed');
    bytes.clear();
  }
}

void main() {
  final payload = utf8.encode('verified model data');
  PublishedModelFile pin({int? size, String? digest}) => PublishedModelFile(
    role: 'model',
    filename: 'model.gguf',
    url: Uri.https('example.test', '/model'),
    sizeBytes: size ?? payload.length,
    sha256: digest ?? sha256.convert(payload).toString(),
    licence: 'test',
  );
  test('publishes only after the full pinned file verifies', () async {
    final tx = _Transaction();
    final progress = <int>[];
    final result = await transferVerifiedModel(
      file: pin(),
      source: Stream.fromIterable([payload.sublist(0, 3), payload.sublist(3)]),
      transaction: tx,
      cancellation: ModelTransferCancellation(),
      onProgress: (received, _) => progress.add(received),
    );
    expect(result.toString(), 'content://example/verified');
    expect(tx.published, payload);
    expect(tx.committed, isTrue);
    expect(tx.aborted, isFalse);
    expect(progress, [3, payload.length]);
  });

  test('short, oversized, corrupt, and failed writes do not replace an existing file', () async {
    for (final scenario in ['short', 'oversized', 'corrupt', 'write']) {
      final tx = _Transaction()..failWrite = scenario == 'write';
      final data = switch (scenario) {
        'short' => payload.sublist(0, payload.length - 1),
        'oversized' => [...payload, 1],
        'corrupt' => List<int>.filled(payload.length, 0),
        _ => payload,
      };
      await expectLater(
        transferVerifiedModel(
          file: pin(),
          source: Stream.value(data),
          transaction: tx,
          cancellation: ModelTransferCancellation(),
        ),
        throwsA(anything),
      );
      expect(tx.committed, isFalse, reason: scenario);
      expect(tx.aborted, isTrue, reason: scenario);
      expect(tx.published, [9], reason: scenario);
    }
  });

  test(
    'cancellation interrupts a stalled stream and aborts the temporary file',
    () async {
      final tx = _Transaction();
      final cancellation = ModelTransferCancellation();
      final source = StreamController<List<int>>();
      final future = transferVerifiedModel(
        file: pin(),
        source: source.stream,
        transaction: tx,
        cancellation: cancellation,
      );
      source.add(payload.sublist(0, 3));
      await Future<void>.delayed(Duration.zero);
      cancellation.cancel();
      await expectLater(
        future.timeout(const Duration(seconds: 2)),
        throwsA(isA<ModelTransferCancelled>()),
      );
      expect(tx.aborted, isTrue);
      expect(tx.committed, isFalse);
      expect(tx.published, [9]);
      await source.close();
    },
  );

  test(
    'owns a source buffer across an asynchronous destination write',
    () async {
      final tx = _Transaction()
        ..writeStarted = Completer<void>()
        ..writeRelease = Completer<void>();
      final source = Uint8List.fromList(payload);
      final future = transferVerifiedModel(
        file: pin(),
        source: Stream.value(source),
        transaction: tx,
        cancellation: ModelTransferCancellation(),
      );
      await tx.writeStarted!.future;
      source.fillRange(0, source.length, 0);
      tx.writeRelease!.complete();
      await future;
      expect(tx.published, payload);
    },
  );

  test(
    'cancellation during a write does not commit the temporary file',
    () async {
      final tx = _Transaction()
        ..writeStarted = Completer<void>()
        ..writeRelease = Completer<void>();
      final cancellation = ModelTransferCancellation();
      final future = transferVerifiedModel(
        file: pin(),
        source: Stream.value(payload),
        transaction: tx,
        cancellation: cancellation,
      );
      await tx.writeStarted!.future;
      cancellation.cancel();
      tx.writeRelease!.complete();
      await expectLater(future, throwsA(isA<ModelTransferCancelled>()));
      expect(tx.committed, isFalse);
      expect(tx.published, [9]);
    },
  );

  test('reports both the transfer failure and failed cleanup', () async {
    final tx = _Transaction()..failAbort = true;
    await expectLater(
      transferVerifiedModel(
        file: pin(),
        source: Stream.value(<int>[]),
        transaction: tx,
        cancellation: ModelTransferCancellation(),
      ),
      throwsA(isA<ModelTransferCleanupFailure>()),
    );
    expect(tx.committed, isFalse);
  });

  group('an interrupted download', () {
    Stream<List<int>> dropsAfter(List<int> head, Object error) async* {
      yield head;
      throw error;
    }

    test('a connection closed partway reads as interrupted at the bytes '
        'received, and the partial file is removed', () async {
      for (final error in <Object>[
        const HttpException('Connection closed while receiving data'),
        const SocketException('Connection reset by peer'),
      ]) {
        final tx = _Transaction();
        final got = transferVerifiedModel(
          file: pin(),
          source: dropsAfter(payload.sublist(0, 5), error),
          transaction: tx,
          cancellation: ModelTransferCancellation(),
        );
        await expectLater(
          got,
          throwsA(
            isA<ModelDownloadInterrupted>()
                .having((e) => e.received, 'received', 5)
                .having((e) => e.total, 'total', payload.length)
                .having((e) => e.cause, 'cause', error),
          ),
        );
        expect(tx.aborted, isTrue);
        expect(tx.committed, isFalse);
        expect(tx.published, [9]);
      }
    });

    test(
      'a body that ends short of the pinned size reads as interrupted',
      () async {
        final tx = _Transaction();
        await expectLater(
          transferVerifiedModel(
            file: pin(),
            source: Stream.value(payload.sublist(0, 4)),
            transaction: tx,
            cancellation: ModelTransferCancellation(),
          ),
          throwsA(
            isA<ModelDownloadInterrupted>().having(
              (e) => e.received,
              'received',
              4,
            ),
          ),
        );
        expect(tx.aborted, isTrue);
      },
    );

    test('a refusal, a wrong checksum, an oversized body and a bad pin '
        'still read as failures', () async {
      final cases = <String, (PublishedModelFile, Stream<List<int>>)>{
        'refused': (
          pin(),
          Stream.error(
            const ModelDownloadRefused('Model download failed (404).'),
          ),
        ),
        'checksum': (pin(), Stream.value(List<int>.filled(payload.length, 0))),
        'oversized': (pin(), Stream.value([...payload, 1])),
        'pin': (pin(digest: 'not-a-digest'), Stream.value(payload)),
      };
      for (final MapEntry(key: name, value: (file, source)) in cases.entries) {
        final tx = _Transaction();
        Object? thrown;
        try {
          await transferVerifiedModel(
            file: file,
            source: source,
            transaction: tx,
            cancellation: ModelTransferCancellation(),
          );
        } catch (error) {
          thrown = error;
        }
        expect(thrown, isNotNull, reason: name);
        expect(thrown, isNot(isA<ModelDownloadInterrupted>()), reason: name);
        expect(tx.aborted, isTrue, reason: name);
        expect(tx.published, [9], reason: name);
      }
    });

    test(
      'a stop during a dropping read is a stop, not an interruption',
      () async {
        final tx = _Transaction();
        final cancellation = ModelTransferCancellation();
        final source = StreamController<List<int>>();
        final got = transferVerifiedModel(
          file: pin(),
          source: source.stream,
          transaction: tx,
          cancellation: cancellation,
        );
        source.add(payload.sublist(0, 3));
        await pumpEventQueue();
        cancellation.cancel();
        source.addError(const HttpException('Connection closed'));
        await expectLater(got, throwsA(isA<ModelTransferCancelled>()));
        expect(tx.aborted, isTrue);
      },
    );

    test('its message rounds as the screen does and parses back', () {
      const e = ModelDownloadInterrupted(859400000, 1517531200);
      expect(
        e.message,
        'Download interrupted at 859 / 1518 MB. '
        'Resume to download it again from the start.',
      );
      expect(interruptedParts(e.message), ('859', '1518'));
      expect(interruptedParts('Model download interrupted.'), isNull);
    });
  });
}
