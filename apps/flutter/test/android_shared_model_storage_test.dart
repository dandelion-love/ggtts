import 'dart:convert';

import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_shared_model_storage.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/verified_model_transfer.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('ggtts/shared_model_storage_test');
  const token = '01234567-89ab-cdef-0123-456789abcdef';
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  final bytes = utf8.encode('model bytes');
  final file = PublishedModelFile(
    role: 'model',
    filename: 'model.gguf',
    url: Uri.https('example.test', '/model'),
    sizeBytes: bytes.length,
    sha256: sha256.convert(bytes).toString(),
    licence: 'test',
  );
  final tree = Uri.parse('content://provider/tree/models');
  tearDown(() => messenger.setMockMethodCallHandler(channel, null));

  test('discovery sends the complete pin and refuses foreign URIs', () async {
    messenger.setMockMethodCallHandler(channel, (call) async {
      expect(call.method, 'findVerified');
      expect(call.arguments, {
        'tree': tree.toString(),
        'filename': file.filename,
        'size': file.sizeBytes,
        'sha256': file.sha256,
      });
      return 'content://provider/document/verified';
    });
    expect(
      await findVerifiedSharedModel(tree, file, channel: channel),
      Uri.parse('content://provider/document/verified'),
    );
    messenger.setMockMethodCallHandler(
      channel,
      (_) async => 'content://foreign/document/verified',
    );
    await expectLater(
      findVerifiedSharedModel(tree, file, channel: channel),
      throwsStateError,
    );
  });

  test(
    'folder selection handles cancel, a granted URI, and an invalid result',
    () async {
      messenger.setMockMethodCallHandler(channel, (_) async => null);
      expect(await chooseSharedModelFolder(channel: channel), isNull);
      messenger.setMockMethodCallHandler(channel, (call) async {
        expect(call.arguments, {'initialTree': tree.toString()});
        return tree.toString();
      });
      expect(
        await chooseSharedModelFolder(channel: channel, initialTree: tree),
        tree,
      );
      await expectLater(
        chooseSharedModelFolder(
          channel: channel,
          initialTree: Uri.file('/tmp/model'),
        ),
        throwsArgumentError,
      );
      messenger.setMockMethodCallHandler(
        channel,
        (_) async => 'file:///tmp/model',
      );
      await expectLater(
        chooseSharedModelFolder(channel: channel),
        throwsStateError,
      );
    },
  );

  test('claims a descriptor lease and explicitly releases it', () async {
    final calls = <String>[];
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call.method);
      if (call.method == 'openLease') {
        return {
          'token': token,
          'paths': {'model': '/proc/self/fd/42'},
        };
      }
      return null;
    });
    final lease = await AndroidSharedModelLease.open(
      tree: tree,
      channel: channel,
      files: [
        SharedModelDocument(
          role: 'model',
          uri: Uri.parse('content://provider/document/model'),
          pin: file,
        ),
      ],
    );
    expect(lease.paths, {'model': '/proc/self/fd/42'});
    expect(calls, ['openLease', 'claimLease']);
    await lease.release();
    await lease.release();
    expect(calls, ['openLease', 'claimLease', 'releaseLease']);
  });

  test(
    'invalid descriptor paths or failed claims release the unclaimed lease',
    () async {
      for (final failure in ['path', 'claim']) {
        final calls = <String>[];
        messenger.setMockMethodCallHandler(channel, (call) async {
          calls.add(call.method);
          if (call.method == 'openLease')
            return {
              'token': token,
              'paths': {
                'model': failure == 'path' ? '/tmp/model' : '/proc/self/fd/42',
              },
            };
          if (call.method == 'claimLease' && failure == 'claim')
            throw PlatformException(code: 'closed');
          return null;
        });
        await expectLater(
          AndroidSharedModelLease.open(
            tree: tree,
            channel: channel,
            files: [
              SharedModelDocument(
                role: 'model',
                uri: Uri.parse('content://provider/document/model'),
                pin: file,
              ),
            ],
          ),
          throwsA(anything),
        );
        expect(calls.last, 'releaseLease', reason: failure);
      }
    },
  );

  test('streams a verified file through the provider transaction', () async {
    final calls = <MethodCall>[];
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      return switch (call.method) {
        'begin' => token,
        'commit' => 'content://provider/document/verified',
        _ => null,
      };
    });
    final transaction = await AndroidSharedModelTransaction.begin(
      tree: tree,
      file: file,
      channel: channel,
    );
    final published = await transferVerifiedModel(
      file: file,
      source: Stream.value(bytes),
      transaction: transaction,
      cancellation: ModelTransferCancellation(),
    );
    expect(published.toString(), 'content://provider/document/verified');
    expect(calls.map((c) => c.method), ['begin', 'write', 'commit']);
    expect((calls.first.arguments as Map)['tree'], tree.toString());
    expect((calls[1].arguments as Map)['bytes'], bytes);
    await transaction.abort();
    expect(calls.map((c) => c.method), ['begin', 'write', 'commit']);
  });

  test('a failed provider write aborts without publishing', () async {
    final calls = <String>[];
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call.method);
      if (call.method == 'begin') return token;
      if (call.method == 'write') throw PlatformException(code: 'write_failed');
      return null;
    });
    final transaction = await AndroidSharedModelTransaction.begin(
      tree: tree,
      file: file,
      channel: channel,
    );
    await expectLater(
      transferVerifiedModel(
        file: file,
        source: Stream.value(bytes),
        transaction: transaction,
        cancellation: ModelTransferCancellation(),
      ),
      throwsA(isA<PlatformException>()),
    );
    expect(calls, ['begin', 'write', 'abort']);
  });

  test(
    'refuses non-document trees and an invalid published authority',
    () async {
      await expectLater(
        AndroidSharedModelTransaction.begin(
          tree: Uri.file('/tmp/model'),
          file: file,
          channel: channel,
        ),
        throwsArgumentError,
      );
      messenger.setMockMethodCallHandler(
        channel,
        (call) async => call.method == 'begin' ? token : 'content://other/file',
      );
      final transaction = await AndroidSharedModelTransaction.begin(
        tree: tree,
        file: file,
        channel: channel,
      );
      await expectLater(transaction.commit(), throwsStateError);
    },
  );

  test(
    'retiring kept partials sends every pin to keep and reads both lists',
    () async {
      messenger.setMockMethodCallHandler(channel, (call) async {
        expect(call.method, 'retirePartials');
        expect(call.arguments, {
          'tree': tree.toString(),
          'keep': [
            {'size': file.sizeBytes, 'sha256': file.sha256},
          ],
        });
        return {
          'deleted': ['.ggtts-0123456789abcdef-42.part'],
          'failed': ['.ggtts-fedcba9876543210-7.part'],
        };
      });
      final retired = await retireKeptPartials(
        tree: tree,
        keep: [file],
        channel: channel,
      );
      expect(retired.deleted, ['.ggtts-0123456789abcdef-42.part']);
      expect(retired.failed, ['.ggtts-fedcba9876543210-7.part']);
      expect(
        () => retireKeptPartials(
          tree: Uri.parse('file:///models'),
          keep: [file],
          channel: channel,
        ),
        throwsArgumentError,
      );
    },
  );
}
