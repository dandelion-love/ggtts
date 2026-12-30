import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/device_profile.dart';
import 'package:ggtts_app/shared_model_install.dart';
import 'package:ggtts_app/shared_model_inventory.dart';
import 'package:ggtts_app/verified_model_transfer.dart';

class Destination implements ModelWriteTransaction {
  Destination(this.uri);
  final Uri uri;
  final bytes = <int>[];
  bool committed = false;
  bool aborted = false;
  @override
  Future<void> write(Uint8List data) async => bytes.addAll(data);
  @override
  Future<Uri> commit() async {
    committed = true;
    return uri;
  }

  @override
  Future<void> abort() async {
    aborted = true;
  }
}

class DelayedCommitDestination extends Destination {
  DelayedCommitDestination(super.uri);
  final started = Completer<void>();
  final resume = Completer<void>();

  @override
  Future<Uri> commit() async {
    started.complete();
    await resume.future;
    return super.commit();
  }
}

/// A partial that outlives its transfer, as the shared folder's `.part` does.
class ResumableDestination extends Destination
    implements ResumableModelWriteTransaction {
  ResumableDestination(super.uri, this.store, this.expected);
  final List<int> store;
  final List<int> expected;
  @override
  late final int kept = store.length;
  bool keptOnEnd = false;
  @override
  Future<void> write(Uint8List data) async {
    await super.write(data);
    store.addAll(data);
  }

  @override
  Future<Uri> commit() async {
    // The stored file is what is verified, kept bytes included.
    if (sha256.convert(store).toString() !=
        sha256.convert(expected).toString()) {
      throw StateError('Stored model failed verification');
    }
    return super.commit();
  }

  @override
  Future<void> abort() async {
    store.clear();
    await super.abort();
  }

  @override
  Future<void> keep() async {
    keptOnEnd = true;
  }
}

/// Serves [body] on the loopback address, with Range when [ranges] is set.
/// The first [dropAfter] requests close the connection after that many bytes.
Future<HttpServer> serveModel(
  List<int> body, {
  bool ranges = true,
  int? dropAt,
  String? contentRange,
  List<String?>? seen,
}) async {
  final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
  var drops = dropAt == null ? 0 : 1;
  server.listen((request) async {
    final range = request.headers.value(HttpHeaders.rangeHeader);
    seen?.add(range);
    final response = request.response;
    var start = 0;
    if (ranges && range != null) {
      start = int.parse(RegExp(r'^bytes=([0-9]+)-$').firstMatch(range)![1]!);
      response.statusCode = HttpStatus.partialContent;
      response.headers.set(
        HttpHeaders.contentRangeHeader,
        contentRange ?? 'bytes $start-${body.length - 1}/${body.length}',
      );
    }
    response.contentLength = body.length - start;
    if (drops > 0) {
      drops--;
      final socket = await response.detachSocket(writeHeaders: true);
      socket.add(body.sublist(start, dropAt));
      await socket.flush();
      socket.destroy();
      return;
    }
    response.add(body.sublist(start));
    await response.close();
  });
  return server;
}

void main() {
  final tree = Uri.parse('content://provider/tree/models');
  PublishedModelFile file(String role, List<int> bytes) => PublishedModelFile(
    role: role,
    filename: '$role.gguf',
    url: Uri.parse('https://example.com/$role'),
    sizeBytes: bytes.length,
    sha256: sha256.convert(bytes).toString(),
    licence: 'test',
  );
  final talker = file('talker', [1, 2, 3]);
  final codec = file('codec', [4, 5]);
  final model = PublishedModel(
    id: 'test',
    title: 'Test',
    description: '',
    engine: 'qwen3-tts',
    sizeBytes: 5,
    voices: 1,
    isDefault: true,
    files: [talker, codec],
  );

  test(
    'existing folder restores a complete model without downloading',
    () async {
      final dir = await Directory.systemTemp.createTemp('ggtts-existing-');
      addTearDown(() => dir.delete(recursive: true));
      final store = SharedModelInventoryStore(
        File('${dir.path}/inventory.json'),
      );
      const plan = SharedInstallPlan(null, {});
      final found = await recoverSharedModel(
        inventory: SharedModelInventory.empty().prefer(tree),
        store: store,
        tree: tree,
        model: model,
        plan: plan,
        fetchOptional: false,
        stopped: () => false,
        find: (folder, pin) async {
          expect(folder, tree);
          return Uri.parse('content://provider/document/${pin.role}');
        },
      );
      expect(found.documentsFor(tree, model)!.length, 2);
      final restored = await recoverSharedModel(
        inventory: await store.load(),
        store: store,
        tree: tree,
        model: model,
        plan: plan,
        fetchOptional: false,
        stopped: () => false,
        find: (_, _) async => fail('complete inventory must not rescan'),
      );
      for (final offline in [true, false]) {
        final result = await installForProfile(
          inventory: restored,
          tree: tree,
          model: model,
          plan: plan,
          fetchOptional: false,
          reconfigure: false,
          offline: offline,
          install: (_) async => fail('unexpected download'),
        );
        expect(result.needsDownload, isFalse);
        expect(result.written, isEmpty);
      }
    },
  );

  test(
    'partial recovery downloads only missing files and skips unused exports',
    () async {
      final dir = await Directory.systemTemp.createTemp('ggtts-partial-');
      addTearDown(() => dir.delete(recursive: true));
      final store = SharedModelInventoryStore(
        File('${dir.path}/inventory.json'),
      );
      final optional = PublishedModelFile(
        role: 'codec_litert',
        filename: 'optional.tflite',
        sizeBytes: 1,
        url: codec.url,
        sha256: 'f' * 64,
        licence: 'test',
        optional: true,
        codecRuntimes: ['litert-gpu'],
      );
      final release = PublishedModel(
        id: model.id,
        title: model.title,
        description: '',
        engine: model.engine,
        sizeBytes: 5,
        voices: 1,
        isDefault: true,
        files: [talker, codec, optional],
      );
      const plan = SharedInstallPlan(null, {'codec_runtime': 'ggml'});
      final checked = <String>[];
      final recovered = await recoverSharedModel(
        inventory: SharedModelInventory.empty().prefer(tree),
        store: store,
        tree: tree,
        model: release,
        plan: plan,
        fetchOptional: true,
        stopped: () => false,
        find: (_, pin) async {
          checked.add(pin.role);
          return pin == talker
              ? Uri.parse('content://provider/document/talker')
              : null;
        },
      );
      expect(checked, ['talker', 'codec']);
      final downloads = <String>[];
      Future<ProfileInstall> run(bool offline) => installForProfile(
        inventory: recovered,
        tree: tree,
        model: release,
        plan: plan,
        fetchOptional: true,
        reconfigure: false,
        offline: offline,
        install: (wants) => installSharedModel(
          inventory: recovered,
          store: store,
          tree: tree,
          model: release,
          wants: wants,
          cancellation: ModelTransferCancellation(),
          destination: (_, pin) async =>
              Destination(Uri.parse('content://provider/document/${pin.role}')),
          source: (pin, _, {from = 0}) async* {
            downloads.add(pin.role);
            yield [4, 5];
          },
        ),
      );
      expect((await run(true)).needsDownload, isTrue);
      expect(downloads, isEmpty);
      expect((await run(false)).written, ['codec']);
      expect(downloads, ['codec']);
      expect((await store.load()).documentsFor(tree, release)!.length, 2);
    },
  );

  test('stopping during final publication records the file and reports cancellation', () async {
    final dir = await Directory.systemTemp.createTemp('ggtts-install-test-');
    addTearDown(() => dir.delete(recursive: true));
    final store = SharedModelInventoryStore(File('${dir.path}/inventory.json'));
    final singleFileModel = PublishedModel(
      id: 'single',
      title: 'Single',
      description: '',
      engine: 'qwen3-tts',
      sizeBytes: talker.sizeBytes,
      voices: 1,
      isDefault: true,
      files: [talker],
    );
    final destination = DelayedCommitDestination(
      Uri.parse('content://provider/document/talker'),
    );
    final cancellation = ModelTransferCancellation();
    final install = installSharedModel(
      store: store,
      inventory: SharedModelInventory.empty(),
      tree: tree,
      model: singleFileModel,
      cancellation: cancellation,
      destination: (_, _) async => destination,
      source: (_, _, {from = 0}) async* {
        yield [1, 2, 3];
      },
    );
    final result = expectLater(install, throwsA(isA<ModelTransferCancelled>()));
    await destination.started.future;
    cancellation.cancel();
    destination.resume.complete();
    await result;
    expect(destination.committed, isTrue);
    expect(destination.aborted, isFalse);
    expect(
      (await store.load()).documentsFor(tree, singleFileModel),
      hasLength(1),
    );
  });

  test(
    'an interrupted installation resumes with only the missing file',
    () async {
      final dir = await Directory.systemTemp.createTemp('ggtts-install-test-');
      addTearDown(() => dir.delete(recursive: true));
      final store = SharedModelInventoryStore(
        File('${dir.path}/inventory.json'),
      );
      final destinations = <String, Destination>{};
      Future<ModelWriteTransaction> destination(
        Uri _,
        PublishedModelFile f,
      ) async => destinations[f.role] = Destination(
        Uri.parse('content://provider/document/${f.role}'),
      );
      Stream<List<int>> failingSource(
        PublishedModelFile f,
        ModelTransferCancellation _, {
        int from = 0,
      }) async* {
        if (f.role == 'codec') throw const HttpException('offline');
        yield [1, 2, 3];
      }

      await expectLater(
        installSharedModel(
          store: store,
          inventory: SharedModelInventory.empty(),
          tree: tree,
          model: model,
          cancellation: ModelTransferCancellation(),
          source: failingSource,
          destination: destination,
        ),
        // A source that drops before its first byte is an interruption at 0 of
        // this file, and at the talker's 3 bytes of the whole download.
        throwsA(
          isA<ModelDownloadInterrupted>()
              .having((e) => e.received, 'received', 3)
              .having((e) => e.total, 'total', 5)
              .having((e) => e.cause, 'cause', isA<HttpException>()),
        ),
      );
      expect(destinations['talker']!.committed, isTrue);
      expect(destinations['codec']!.aborted, isTrue);
      final partial = await store.load();
      expect(partial.missingFilesFor(tree, model), [codec]);
      final requested = <String>[];
      final complete = await installSharedModel(
        store: store,
        inventory: partial,
        tree: tree,
        model: model,
        cancellation: ModelTransferCancellation(),
        destination: destination,
        source: (f, _, {from = 0}) async* {
          requested.add(f.role);
          yield [4, 5];
        },
      );
      expect(requested, ['codec']);
      expect(complete.documentsFor(tree, model), hasLength(2));
      expect((await store.load()).documentsFor(tree, model), hasLength(2));
    },
  );

  test(
    'a synchronously failing source aborts its temporary document',
    () async {
      final dir = await Directory.systemTemp.createTemp('ggtts-install-test-');
      addTearDown(() => dir.delete(recursive: true));
      final destination = Destination(
        Uri.parse('content://provider/document/temp'),
      );
      await expectLater(
        installSharedModel(
          store: SharedModelInventoryStore(File('${dir.path}/inventory.json')),
          inventory: SharedModelInventory.empty(),
          tree: tree,
          model: model,
          cancellation: ModelTransferCancellation(),
          destination: (_, _) async => destination,
          source: (_, _, {from = 0}) => throw StateError('source failed'),
        ),
        throwsStateError,
      );
      expect(destination.aborted, isTrue);
      expect(destination.committed, isFalse);
    },
  );

  test('a corrupt download is not recorded or published', () async {
    final dir = await Directory.systemTemp.createTemp('ggtts-install-test-');
    addTearDown(() => dir.delete(recursive: true));
    final store = SharedModelInventoryStore(File('${dir.path}/inventory.json'));
    final destination = Destination(
      Uri.parse('content://provider/document/temp'),
    );
    await expectLater(
      installSharedModel(
        store: store,
        inventory: SharedModelInventory.empty(),
        tree: tree,
        model: model,
        cancellation: ModelTransferCancellation(),
        destination: (_, _) async => destination,
        source: (_, _, {from = 0}) async* {
          yield [9, 9, 9];
        },
      ),
      throwsFormatException,
    );
    expect(destination.aborted, isTrue);
    expect(destination.committed, isFalse);
    expect((await store.load()).missingFilesFor(tree, model), [talker, codec]);
  });

  test(
    'reuses verified private cache and falls back when it was changed',
    () async {
      final dir = await Directory.systemTemp.createTemp(
        'ggtts-cache-move-test-',
      );
      addTearDown(() => dir.delete(recursive: true));
      final cached = File(
        '${dir.path}/models/${talker.sha256}/${talker.filename}',
      );
      await cached.parent.create(recursive: true);
      await cached.writeAsBytes([1, 2, 3]);
      var networkRequests = 0;
      final source = preferCachedModelSource(
        dir,
        fallback: (_, _, {from = 0}) async* {
          networkRequests++;
          yield [7];
        },
      );
      expect(
        await source(
          talker,
          ModelTransferCancellation(),
        ).expand((x) => x).toList(),
        [1, 2, 3],
      );
      expect(networkRequests, 0);
      await cached.writeAsBytes([3, 2, 1]);
      expect(
        await source(
          talker,
          ModelTransferCancellation(),
        ).expand((x) => x).toList(),
        [7],
      );
      expect(networkRequests, 1);
    },
  );

  group('resuming from the bytes already kept', () {
    final body = List<int>.generate(4096, (i) => (i * 7) % 251);
    PublishedModelFile served(HttpServer server) => PublishedModelFile(
      role: 'talker',
      filename: 'talker.gguf',
      url: Uri.parse('http://127.0.0.1:${server.port}/talker.gguf'),
      sizeBytes: body.length,
      sha256: sha256.convert(body).toString(),
      licence: 'test',
    );
    PublishedModel single(PublishedModelFile f) => PublishedModel(
      id: 'test',
      title: 'Test',
      description: '',
      engine: 'qwen3-tts',
      sizeBytes: f.sizeBytes,
      voices: 1,
      isDefault: true,
      files: [f],
    );

    Future<(List<int>, ResumableDestination?)> install(
      HttpServer server,
      List<int> store,
      List<ResumableDestination> made,
    ) async {
      final dir = await Directory.systemTemp.createTemp('ggtts-resume-');
      addTearDown(() => dir.delete(recursive: true));
      final f = served(server);
      final store0 = SharedModelInventoryStore(File('${dir.path}/i.json'));
      await installSharedModel(
        store: store0,
        inventory: SharedModelInventory.empty(),
        tree: tree,
        model: single(f),
        cancellation: ModelTransferCancellation(),
        source: loopbackModelSource,
        destination: (_, _) async {
          final d = ResumableDestination(
            Uri.parse('content://provider/document/talker'),
            store,
            body,
          );
          made.add(d);
          return d;
        },
      );
      return (store, made.isEmpty ? null : made.last);
    }

    test('a dropped connection keeps the bytes, and the retry asks only for '
        'the rest', () async {
      final seen = <String?>[];
      final server = await serveModel(body, dropAt: 1500, seen: seen);
      addTearDown(server.close);
      final store = <int>[];
      final made = <ResumableDestination>[];
      await expectLater(
        install(server, store, made),
        throwsA(
          isA<ModelDownloadInterrupted>().having(
            (e) => e.received,
            'received',
            1500,
          ),
        ),
      );
      expect(made.single.keptOnEnd, isTrue);
      expect(made.single.aborted, isFalse);
      expect(store, body.sublist(0, 1500));

      await install(server, store, made);
      expect(made.last.kept, 1500);
      expect(made.last.committed, isTrue);
      expect(store, body);
      expect(seen, [null, 'bytes=1500-']);
    });

    for (final (name, ranges, contentRange) in [
      ('a server that ignores Range (200)', false, null),
      ('a Content-Range that starts elsewhere', true, 'bytes 0-4095/4096'),
      ('a Content-Range for another size', true, 'bytes 1500-4094/4095'),
      ('a malformed Content-Range', true, 'bytes 1500-'),
    ]) {
      test('$name restarts cleanly from zero', () async {
        final seen = <String?>[];
        final server = await serveModel(
          body,
          ranges: ranges,
          contentRange: contentRange,
          seen: seen,
        );
        addTearDown(server.close);
        final store = body.sublist(0, 1500);
        final made = <ResumableDestination>[];
        await install(server, store, made);
        expect(made.first.kept, 1500);
        expect(made.first.aborted, isTrue);
        expect(made.last.kept, 0);
        expect(made.last.committed, isTrue);
        expect(store, body);
        expect(seen, ['bytes=1500-', null]);
      });
    }

    test('kept bytes from content that has since changed fail the final '
        'SHA-256 and restart from zero', () async {
      final server = await serveModel(body);
      addTearDown(server.close);
      final store = List<int>.filled(1500, 9, growable: true);
      final made = <ResumableDestination>[];
      await install(server, store, made);
      expect(made.first.aborted, isTrue);
      expect(made.first.committed, isFalse);
      expect(made.last.kept, 0);
      expect(store, body);
    });

    test('a stop deletes the kept bytes instead of keeping them', () async {
      final store = body.sublist(0, 1500);
      final d = ResumableDestination(
        Uri.parse('content://provider/document/talker'),
        store,
        body,
      );
      final cancellation = ModelTransferCancellation();
      final f = PublishedModelFile(
        role: 'talker',
        filename: 'talker.gguf',
        url: Uri.parse('https://example.com/talker'),
        sizeBytes: body.length,
        sha256: sha256.convert(body).toString(),
        licence: 'test',
      );
      await expectLater(
        transferVerifiedModel(
          file: f,
          source: (() async* {
            yield body.sublist(1500, 2000);
            cancellation.cancel();
            yield body.sublist(2000);
          })(),
          transaction: d,
          cancellation: cancellation,
        ),
        throwsA(isA<ModelTransferCancelled>()),
      );
      expect(d.aborted, isTrue);
      expect(d.keptOnEnd, isFalse);
      expect(store, isEmpty);
    });
  });

  group('retiring kept partials', () {
    Future<Destination> install({
      required Future<void> Function(Uri tree) retire,
      required List<String> order,
    }) async {
      final dir = await Directory.systemTemp.createTemp('ggtts-retire-');
      addTearDown(() => dir.delete(recursive: true));
      final destination = Destination(
        Uri.parse('content://provider/document/talker'),
      );
      final single = PublishedModel(
        id: 'test',
        title: 'Test',
        description: '',
        engine: 'qwen3-tts',
        sizeBytes: talker.sizeBytes,
        voices: 1,
        isDefault: true,
        files: [talker],
      );
      await installSharedModel(
        store: SharedModelInventoryStore(File('${dir.path}/i.json')),
        inventory: SharedModelInventory.empty(),
        tree: tree,
        model: single,
        cancellation: ModelTransferCancellation(),
        retirePartials: retire,
        destination: (_, _) async => destination,
        source: (_, _, {from = 0}) async* {
          order.add('download');
          yield [1, 2, 3];
        },
      );
      return destination;
    }

    test('runs for the chosen folder before any download', () async {
      final order = <String>[];
      final destination = await install(
        order: order,
        retire: (t) async {
          expect(t, tree);
          order.add('retire');
        },
      );
      expect(order, ['retire', 'download']);
      expect(destination.committed, isTrue);
    });

    test('a failed cleanup is logged and the model still installs', () async {
      final order = <String>[];
      final destination = await install(
        order: order,
        retire: (_) async => throw StateError('provider refused'),
      );
      expect(order, ['download']);
      expect(destination.committed, isTrue);
    });
  });
}
