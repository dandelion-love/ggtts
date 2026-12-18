import 'dart:io';

import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_shared_model_storage.dart';
import 'package:ggtts_app/device_profile.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/shared_model_install.dart';
import 'package:ggtts_app/shared_model_inventory.dart';
import 'package:ggtts_app/verified_model_transfer.dart';

class _NoNetwork extends HttpOverrides {
  int attempts = 0;

  @override
  HttpClient createHttpClient(SecurityContext? context) {
    attempts++;
    throw StateError('Model recovery must not open an HTTP client');
  }
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test(
    'first use of a populated Android folder leases models offline',
    () async {
      final dir = await Directory.systemTemp.createTemp('ggtts-folder-proof-');
      addTearDown(() => dir.delete(recursive: true));
      final store = SharedModelInventoryStore(
        File('${dir.path}/inventory.json'),
      );
      const channel = MethodChannel('ggtts/shared_model_storage');
      final messenger =
          TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
      addTearDown(() => messenger.setMockMethodCallHandler(channel, null));

      const tree = 'content://provider/tree/models';
      const token = '11111111-1111-1111-1111-111111111111';
      final bytesByName = {
        'talker.gguf': [1, 2, 3],
        'codec.gguf': [4, 5],
      };
      String uriFor(String name) => '$tree/document/$name';
      PublishedModelFile pin(String role, String name) => PublishedModelFile(
        role: role,
        filename: name,
        url: Uri.https('example.invalid', '/$name'),
        sizeBytes: bytesByName[name]!.length,
        sha256: sha256.convert(bytesByName[name]!).toString(),
        licence: 'test',
      );
      final model = PublishedModel(
        id: 'fixture',
        title: 'Fixture',
        description: '',
        engine: 'qwen3-tts',
        sizeBytes: 5,
        voices: 1,
        isDefault: true,
        files: [pin('talker', 'talker.gguf'), pin('codec', 'codec.gguf')],
      );
      final events = <String>[];
      messenger.setMockMethodCallHandler(channel, (call) async {
        final arguments = (call.arguments as Map?) ?? const {};
        events.add(call.method);
        switch (call.method) {
          case 'chooseFolder':
            expect(arguments, isEmpty);
            return tree;
          case 'findVerified':
            expect(arguments['tree'], tree);
            final name = arguments['filename'] as String;
            final bytes = bytesByName[name];
            if (bytes == null ||
                arguments['size'] != bytes.length ||
                arguments['sha256'] != sha256.convert(bytes).toString()) {
              return null;
            }
            return uriFor(name);
          case 'openLease':
            expect(arguments['tree'], tree);
            final files = arguments['files'] as List;
            expect(files, [
              for (final file in model.files!)
                {
                  'role': file.role == 'talker' ? 'model' : file.role,
                  'uri': uriFor(file.filename),
                  'size': file.sizeBytes,
                  'sha256': file.sha256,
                },
            ]);
            return {
              'token': token,
              'paths': {
                'model': '/proc/self/fd/10',
                'codec': '/proc/self/fd/11',
              },
            };
          case 'claimLease':
          case 'releaseLease':
            expect(arguments, {'token': token});
            return null;
          default:
            fail('Unexpected provider operation: ${call.method}');
        }
      });

      final initial = await store.load();
      expect(initial.preferredTree, isNull);
      final selected = (await chooseSharedModelFolder())!;
      final preferred = initial.prefer(selected);
      await store.save(preferred);
      expect(preferred.documentsFor(selected, model), isNull);

      const plan = SharedInstallPlan(null, {});
      final network = _NoNetwork();
      await HttpOverrides.runWithHttpOverrides(() async {
        final recovered = await recoverSharedModel(
          inventory: preferred,
          store: store,
          tree: selected,
          model: model,
          plan: plan,
          fetchOptional: false,
          stopped: () => false,
        );
        for (final offline in [true, false]) {
          var installAttempts = 0;
          final installation = await installForProfile(
            inventory: recovered,
            tree: selected,
            model: model,
            plan: plan,
            fetchOptional: false,
            reconfigure: false,
            offline: offline,
            install: (wants) {
              installAttempts++;
              return installSharedModel(
                store: store,
                inventory: recovered,
                tree: selected,
                model: model,
                cancellation: ModelTransferCancellation(),
                wants: wants,
              );
            },
          );
          expect(installation.needsDownload, isFalse);
          expect(installation.written, isEmpty);
          expect(installAttempts, 0);
        }
      }, network);
      expect(network.attempts, 0);

      final persisted = await store.load();
      expect(persisted.preferredTree, selected);
      final lease = await AndroidSharedModelLease.open(
        tree: selected,
        files: persisted.documentsFor(selected, model)!,
      );
      try {
        expect(lease.paths.keys, unorderedEquals(['model', 'codec']));
      } finally {
        await lease.release();
      }
      expect(events, [
        'chooseFolder',
        'findVerified',
        'findVerified',
        'openLease',
        'claimLease',
        'releaseLease',
      ]);
    },
  );
}
