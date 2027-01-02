import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart' as crypto;
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/app_update.dart';
import 'package:ggtts_app/model_download_notice.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:material_ui/material_ui.dart';

Map<String, Object?> release({
  String tag = 'v1.1.6',
  bool prerelease = false,
  String? name,
  Object? digest,
  String? url,
  Object? size = 1000,
}) {
  name ??= 'ggtts-$tag-flutter-android.apk';
  return {
    'tag_name': tag,
    'draft': false,
    'prerelease': prerelease,
    'assets': [
      {'name': 'ggtts-$tag-android-sample-debug.apk', 'size': 9},
      {
        'name': name,
        'size': size,
        'digest': digest ?? 'sha256:${'a' * 64}',
        'browser_download_url':
            url ??
            'https://github.com/dandelion-love/ggtts/releases/download/$tag/$name',
      },
    ],
  };
}

AppUpdate update(List<int> bytes, Uri url, {String tag = 'v1.1.6'}) =>
    AppUpdate(
      version: AppVersion.tryParse(tag)!,
      url: url,
      sizeBytes: bytes.length,
      sha256: crypto.sha256.convert(bytes).toString(),
    );

class FakeSource extends AppUpdateSource {
  AppUpdate? next;
  int checks = 0, downloads = 0;
  Object? downloadError;
  Completer<void>? gate;

  @override
  Future<AppUpdate> latest() async {
    checks++;
    return next ?? (throw const SocketException('offline'));
  }

  @override
  Future<void> download(
    AppUpdate update,
    File file, {
    required AppUpdateCancellation cancellation,
    required void Function(int received) onReceived,
  }) async {
    downloads++;
    onReceived(update.sizeBytes ~/ 2);
    if (gate case final gate?) {
      await Future.any([gate.future, cancellation.whenCancelled]);
    }
    if (cancellation.isCancelled) throw const AppUpdateCancelled();
    if (downloadError case final error?) throw error;
    onReceived(update.sizeBytes);
  }
}

class FakeDevice extends AppUpdateDevice {
  FakeDevice();
  String version = '1.1.5';
  bool updatable = true, mayInstall = true;
  int asks = 0, installs = 0;
  AppInstallEnd end = AppInstallEnd.cancelled;
  AppInstallEnd? refusal;
  Completer<AppInstallEnd>? answer;
  void Function()? whileCopying;
  int copies = 0, discards = 0;

  @override
  Future<AppInstallation> installation() async => (
    version: version,
    build: '100100599',
    updatable: updatable,
    mayInstall: mayInstall,
  );
  @override
  Future<void> askToInstall() async => asks++;
  @override
  Future<void> discard() async => discards++;
  @override
  Future<AppInstallEnd?> prepare(File file, AppUpdate update) async {
    copies++;
    whileCopying?.call();
    return refusal;
  }

  @override
  Future<AppInstallEnd> commit() async {
    installs++;
    final waiting = answer;
    return waiting == null ? end : await waiting.future;
  }
}

/// What the notification was told, in order.
class FakeNotice extends ModelDownloadNotice {
  final said = <String>[];
  @override
  Future<void> start(String title, {String? channel, String? stop}) async =>
      said.add('start $title / $channel');
  @override
  Future<void> progress(
    int received,
    int total, {
    String? text,
    String? paused,
  }) async => said.add('progress $received of $total');
  @override
  Future<void> stop() async => said.add('stop');
  @override
  Future<void> finished(
    String title,
    String text, {
    bool failed = false,
  }) async => said.add('finished $title / $text');
  @override
  Future<void> clear() async => said.add('clear');
}

class MemoryStore extends SettingsStore {
  MemoryStore() : super(File('/unused'));
  @override
  Future<Map<String, Object?>> load() async => {};
}

void main() {
  test('versions order by number, a candidate before its release', () {
    final ordered = [
      '1.0.9',
      '1.0.10-rc.2',
      '1.0.10-rc.10',
      '1.0.10',
      '1.1.0',
      '2.0.0',
    ].map((v) => AppVersion.tryParse(v)!).toList();
    for (var i = 1; i < ordered.length; i++) {
      expect(ordered[i - 1].compareTo(ordered[i]), lessThan(0));
      expect(ordered[i].compareTo(ordered[i - 1]), greaterThan(0));
    }
    expect(
      AppVersion.tryParse('v1.1.5')!.compareTo(AppVersion.tryParse('1.1.5')!),
      0,
    );
    for (final bad in [null, '', '1.1', '1.1.5+1', 'v1.1.5-beta', '1.1.5.1']) {
      expect(AppVersion.tryParse(bad), isNull, reason: '$bad');
    }
  });

  test('an app without the focus is on the screen, a hidden one is not', () {
    expect(AppLifecycleState.values.where(appOnScreen), [
      AppLifecycleState.resumed,
      AppLifecycleState.inactive,
    ]);
    expect(appOnScreen(null), isFalse);
  });

  test('only the reader APK of a published release is accepted', () {
    final found = AppUpdate.fromRelease(release());
    expect('${found.version}', '1.1.6');
    expect(found.sizeBytes, 1000);
    expect(found.sha256, 'a' * 64);
    expect(found.url.pathSegments.last, 'ggtts-v1.1.6-flutter-android.apk');

    for (final (reason, json) in <(String, Object?)>[
      ('a pre-release', release(prerelease: true)),
      ('another tag form', release(tag: 'nightly')),
      ('no reader APK', release(name: 'ggtts-v1.1.6-android-sample-debug.apk')),
      ('a draft', release()..['draft'] = true),
      (
        'two reader APKs',
        release()..update('assets', (all) => [...all as List, ...all]),
      ),
      (
        "another release's APK",
        release(name: 'ggtts-v1.1.7-flutter-android.apk'),
      ),
      ('no digest', release(digest: 'md5:0')),
      ('another host', release(url: 'https://example.com/a.apk')),
      ('an empty file', release(size: 0)),
      ('a huge file', release(size: AppUpdate.maximumBytes + 1)),
      ('no object', []),
    ]) {
      expect(
        () => AppUpdate.fromRelease(json),
        throwsFormatException,
        reason: reason,
      );
    }
  });

  test('only GitHub over HTTPS is opened', () {
    for (final good in [
      'https://github.com/x',
      'https://api.github.com/x',
      'https://release-assets.githubusercontent.com/x',
    ]) {
      expect(githubReleaseHost(Uri.parse(good)), isTrue, reason: good);
    }
    for (final bad in [
      'http://github.com/x',
      'https://github.com.example.com/x',
      'https://evilgithubusercontent.com/x',
      'https://user@github.com/x',
      'https://github.com:8443/x',
    ]) {
      expect(githubReleaseHost(Uri.parse(bad)), isFalse, reason: bad);
    }
  });

  group('over the network', () {
    late HttpServer server;
    late Directory folder;
    late File file;
    final bytes = List<int>.generate(300000, (i) => i % 251);
    void Function(HttpRequest request)? answer;

    Uri at(String path) =>
        Uri.parse('http://${server.address.address}:${server.port}$path');
    AppUpdateSource source() => AppUpdateSource(
      latest: at('/latest'),
      allowed: (uri) => uri.host == server.address.address,
      patience: const Duration(seconds: 5),
    );
    Future<void> download(
      AppUpdate wanted, {
      AppUpdateCancellation? cancellation,
      void Function(int)? onReceived,
    }) => source().download(
      wanted,
      file,
      cancellation: cancellation ?? AppUpdateCancellation(),
      onReceived: onReceived ?? (_) {},
    );

    HttpOverrides? stub;
    setUp(() async {
      // The widget tests below replace every HttpClient with one that answers
      // 400. These talk to a server of their own on this machine.
      stub = HttpOverrides.current;
      HttpOverrides.global = null;
      server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      server.listen((request) => answer!(request));
      folder = Directory.systemTemp.createTempSync('ggtts-app-update-');
      file = File('${folder.path}/app-update/ggtts-update.apk');
    });
    tearDown(() async {
      HttpOverrides.global = stub;
      await server.close(force: true);
      folder.deleteSync(recursive: true);
    });

    test('a check reads the release, and a refusal is an error', () async {
      answer = (request) => request.response
        ..write(jsonEncode(release()))
        ..close();
      expect('${(await source().latest()).version}', '1.1.6');
      answer = (request) => request.response
        ..statusCode = 403
        ..close();
      await expectLater(source().latest(), throwsA(isA<HttpException>()));
    });

    test('a download follows its redirect and keeps matching bytes', () async {
      answer = (request) {
        if (request.uri.path == '/apk') {
          request.response
            ..statusCode = 302
            ..headers.set('location', '/store')
            ..close();
        } else {
          request.response
            ..add(bytes)
            ..close();
        }
      };
      var last = 0;
      await download(update(bytes, at('/apk')), onReceived: (n) => last = n);
      expect(file.readAsBytesSync(), bytes);
      expect(last, bytes.length);
    });

    test('a redirect to another host is refused', () async {
      answer = (request) => request.response
        ..statusCode = 302
        ..headers.set('location', 'http://localhost:${server.port}/store')
        ..close();
      await expectLater(
        download(update(bytes, at('/apk'))),
        throwsFormatException,
      );
      expect(file.existsSync(), isFalse);
    });

    test('altered, short and long downloads leave no file', () async {
      for (final sent in [
        [...bytes]..[1000] ^= 1,
        bytes.sublist(1),
        [...bytes, 0],
      ]) {
        answer = (request) => request.response
          ..add(sent)
          ..close();
        await expectLater(
          download(update(bytes, at('/apk'))),
          throwsA(isA<AppUpdateMismatch>()),
        );
        expect(file.existsSync(), isFalse);
      }
    });

    test('a stopped download ends at once and leaves no file', () async {
      answer = (request) async {
        request.response.bufferOutput = false;
        request.response.add(bytes.sublist(0, 1000));
        await request.response.flush();
      };
      final cancellation = AppUpdateCancellation();
      await expectLater(
        download(
          update(bytes, at('/apk')),
          cancellation: cancellation,
          onReceived: (_) => cancellation.cancel(),
        ),
        throwsA(isA<AppUpdateCancelled>()),
      );
      expect(file.existsSync(), isFalse);
    });
  });

  group('the controller', () {
    late FakeSource source;
    late FakeDevice device;
    late FakeNotice notice;
    late Directory folder;
    late Map<String, Object?> stored;
    late bool free;
    late DateTime now;
    final newer = update([1, 2, 3, 4], Uri.parse('https://github.com/x'));

    setUp(() {
      source = FakeSource()..next = newer;
      device = FakeDevice();
      notice = FakeNotice();
      folder = Directory('${Directory.systemTemp.path}/ggtts-no-such-update');
      stored = {};
      free = true;
      now = DateTime.utc(2027, 1, 10, 12);
    });

    Future<AppUpdateController> started() async {
      final controller = AppUpdateController(
        folder: () async => folder,
        mayInterrupt: () => free,
        source: source,
        device: device,
        notice: notice,
        words: (update) => (
          title: 'ggtts ${update.version}',
          channel: 'App updates',
          ready: 'Ready to install',
          failed: 'Did not finish',
        ),
        now: () => now,
      );
      addTearDown(controller.dispose);
      await controller.start(
        load: () async => stored,
        save: (patch) async => stored = {...stored, ...patch},
      );
      return controller;
    }

    test('nothing is asked of the network until the person asks', () async {
      final controller = await started();
      expect(controller.automatic, isFalse);
      expect(source.checks, 0);
      await controller.check();
      expect(source.checks, 1);
      expect(controller.phase, AppUpdatePhase.available);
      expect(source.downloads, 0);
    });

    test(
      'the daily check runs once a day, and after a clock set back',
      () async {
        stored = {appUpdateAutomaticPreference: true};
        await started();
        expect(source.checks, 1);
        now = now.add(const Duration(hours: 23));
        await started();
        expect(source.checks, 1);
        now = now.add(const Duration(hours: 1));
        await started();
        expect(source.checks, 2);
        now = now.subtract(const Duration(days: 30));
        await started();
        expect(source.checks, 3);
      },
    );

    test('a failed daily check is silent and tried again', () async {
      stored = {appUpdateAutomaticPreference: true};
      source.next = null;
      final controller = await started();
      expect(controller.problem, isNull);
      expect(stored.containsKey(appUpdateCheckedPreference), isFalse);
      await controller.check();
      expect(controller.problem, AppUpdateProblem.check);
    });

    test('the same or an older release is no update', () async {
      device.version = '1.1.6';
      final controller = await started();
      await controller.check();
      expect(controller.phase, AppUpdatePhase.current);
      expect(controller.update, isNull);
      device.version = '1.2.0-rc.1';
      final ahead = await started();
      await ahead.check();
      expect(ahead.update, isNull);
    });

    test('a debug build or another application id is never updated', () async {
      device.updatable = false;
      stored = {appUpdateAutomaticPreference: true};
      final controller = await started();
      await controller.check();
      expect(controller.updatable, isFalse);
      expect(source.checks, 0);
    });

    test('permission is asked for before the download', () async {
      device.mayInstall = false;
      final controller = await started();
      await controller.check();
      await controller.download();
      expect(controller.problem, AppUpdateProblem.permission);
      expect(source.downloads, 0);
      await controller.askToInstall();
      expect(device.asks, 1);
      expect(controller.problem, isNull);
      device.mayInstall = true;
      await controller.download();
      expect(source.downloads, 1);
      expect(device.installs, 1);
    });

    test('a read started meanwhile is not interrupted', () async {
      final controller = await started();
      await controller.check();
      free = false;
      await controller.download();
      expect(controller.phase, AppUpdatePhase.ready);
      await controller.install();
      expect(device.copies, 0);
      expect(controller.problem, AppUpdateProblem.busy);
      free = true;
      await controller.install();
      expect(device.installs, 1);
    });

    test('a read started during the copy stops the install', () async {
      final controller = await started();
      await controller.check();
      device.whileCopying = () => free = false;
      await controller.download();
      expect(device.copies, 1);
      expect(device.installs, 0);
      // Once at the start, and once for the copy that was not used.
      expect(device.discards, 2);
      expect(controller.phase, AppUpdatePhase.ready);
      expect(controller.problem, AppUpdateProblem.busy);
    });

    test('a copy that is refused is never handed to Android', () async {
      device.refusal = AppInstallEnd.unverified;
      final controller = await started();
      await controller.check();
      await controller.download();
      expect(device.installs, 0);
      expect(controller.phase, AppUpdatePhase.available);
      expect(controller.problem, AppUpdateProblem.unverified);
    });

    test(
      'a found update is offered after a restart, until installed',
      () async {
        stored = {appUpdateAutomaticPreference: true};
        await started();
        expect(source.checks, 1);
        stored = (jsonDecode(jsonEncode(stored)) as Map).cast();
        final again = await started();
        expect(source.checks, 1);
        expect(again.phase, AppUpdatePhase.available);
        expect(again.update!.sha256, newer.sha256);
        expect(again.update!.url.host, 'github.com');
        device.version = '1.1.6';
        expect((await started()).update, isNull);
        device.version = '1.1.5';
        stored[appUpdateFoundPreference] = {'version': '9.0.0', 'size': -1};
        expect((await started()).update, isNull);
      },
    );

    test('a stored offer is replaced by a newer one, or cleared', () async {
      stored = {appUpdateFoundPreference: newer.toJson()};
      source.next = update([5, 6], newer.url, tag: 'v1.1.9');
      final controller = await started();
      expect('${controller.update!.version}', '1.1.6');
      await controller.check();
      expect('${controller.update!.version}', '1.1.9');
      expect((stored[appUpdateFoundPreference] as Map)['version'], '1.1.9');
      source.next = update([5, 6], newer.url, tag: 'v1.1.5');
      await controller.check();
      expect(controller.phase, AppUpdatePhase.current);
      expect(stored[appUpdateFoundPreference], isNull);
    });

    test(
      'the download is background work, and says when it is ready',
      () async {
        final controller = await started();
        await controller.check();
        notice.said.clear();
        free = false; // the person has left ggtts
        await controller.download();
        expect(controller.phase, AppUpdatePhase.ready);
        expect(device.installs, 0);
        expect(notice.said, [
          'start ggtts ${newer.version} / App updates',
          'progress 2 of 4',
          'progress 4 of 4',
          'stop',
          'finished ggtts ${newer.version} / Ready to install',
        ]);
        notice.said.clear();
        free = true;
        await controller.install();
        expect(notice.said, ['clear']);
        expect(device.installs, 1);
      },
    );

    test('a download that fails or is stopped ends its notification', () async {
      final controller = await started();
      await controller.check();
      source.downloadError = const SocketException('gone');
      await controller.download();
      expect(notice.said.last, 'stop');
      // Away from Settings, the person is told.
      free = false;
      await controller.download();
      expect(
        notice.said.last,
        'finished ggtts ${newer.version} / Did not finish',
      );
      notice.said.clear();
      source
        ..downloadError = null
        ..gate = Completer();
      final running = controller.download();
      await pumpEventQueue();
      controller.cancelDownload();
      await running;
      expect(controller.phase, AppUpdatePhase.available);
      expect(notice.said.last, 'stop');
      expect(notice.said.where((line) => line.startsWith('finished')), isEmpty);
    });

    test(
      'a finished download outlives the app, a partial one does not',
      () async {
        folder = Directory.systemTemp.createTempSync('ggtts-update-');
        addTearDown(() {
          if (folder.existsSync()) folder.deleteSync(recursive: true);
        });
        final apk = File('${folder.path}/ggtts-update.apk')
          ..writeAsBytesSync([1, 2, 3, 4]);
        stored = {appUpdateFoundPreference: newer.toJson()};
        final whole = await started();
        expect(whole.phase, AppUpdatePhase.ready);
        expect(apk.existsSync(), isTrue);
        await whole.install();
        expect(device.copies, 1);
        expect(source.downloads, 0);

        // A newer release replaces it; the same one, or no answer, does not.
        await whole.check();
        expect(whole.phase, AppUpdatePhase.ready);
        source.next = null;
        await whole.check();
        expect(whole.phase, AppUpdatePhase.ready);
        expect(whole.problem, AppUpdateProblem.check);
        expect(apk.existsSync(), isTrue);
        source.next = update(
          [5],
          Uri.parse('https://github.com/x'),
          tag: 'v1.1.7',
        );
        await whole.check();
        expect(whole.phase, AppUpdatePhase.available);
        expect('${whole.update!.version}', '1.1.7');
        expect(apk.existsSync(), isFalse);

        // What Android refused is not offered for installing after a restart.
        stored = {appUpdateFoundPreference: newer.toJson()};
        apk.writeAsBytesSync([1, 2, 3, 4]);
        final refused = await started();
        device.end = AppInstallEnd.conflict;
        await refused.install();
        expect(refused.phase, AppUpdatePhase.available);
        expect(apk.existsSync(), isFalse);

        apk.writeAsBytesSync([1, 2, 3]);
        final partial = await started();
        expect(partial.phase, AppUpdatePhase.available);
        expect(apk.existsSync(), isFalse);
      },
    );

    test('a second press while downloading does nothing', () async {
      source.gate = Completer();
      final controller = await started();
      await controller.check();
      final first = controller.download();
      await controller.download();
      source.gate!.complete();
      await first;
      expect(source.downloads, 1);
    });

    test('Stop returns to the offer without a problem', () async {
      source.gate = Completer();
      final controller = await started();
      await controller.check();
      final running = controller.download();
      await pumpEventQueue();
      expect(controller.phase, AppUpdatePhase.downloading);
      controller.cancelDownload();
      await running;
      expect(controller.phase, AppUpdatePhase.available);
      expect(controller.problem, isNull);
      expect(device.installs, 0);
    });

    test('each failure says what went wrong', () async {
      for (final (error, problem) in <(Object, AppUpdateProblem)>[
        (const AppUpdateMismatch(), AppUpdateProblem.unverified),
        (
          const FileSystemException('full', '', OSError('', 28)),
          AppUpdateProblem.storage,
        ),
        (const FileSystemException('gone'), AppUpdateProblem.download),
        (const SocketException('lost'), AppUpdateProblem.download),
      ]) {
        source.downloadError = error;
        final controller = await started();
        await controller.check();
        await controller.download();
        expect(controller.phase, AppUpdatePhase.available);
        expect(controller.problem, problem);
      }
      source.downloadError = null;
      for (final (end, phase, problem)
          in <(AppInstallEnd, AppUpdatePhase, AppUpdateProblem?)>[
            (AppInstallEnd.cancelled, AppUpdatePhase.ready, null),
            (
              AppInstallEnd.conflict,
              AppUpdatePhase.available,
              AppUpdateProblem.conflict,
            ),
            (AppInstallEnd.busy, AppUpdatePhase.ready, AppUpdateProblem.busy),
            (
              AppInstallEnd.storage,
              AppUpdatePhase.ready,
              AppUpdateProblem.storage,
            ),
            (
              AppInstallEnd.failed,
              AppUpdatePhase.ready,
              AppUpdateProblem.install,
            ),
            (
              AppInstallEnd.unverified,
              AppUpdatePhase.available,
              AppUpdateProblem.unverified,
            ),
          ]) {
        device.end = end;
        final controller = await started();
        await controller.check();
        await controller.download();
        expect(controller.phase, phase, reason: '$end');
        expect(controller.problem, problem, reason: '$end');
      }
    });

    testWidgets('Settings offers the update, then installs it', (tester) async {
      // The start looks at the real cache folder, which fake time never ends.
      final controller = (await tester.runAsync(started))!;
      device.answer = Completer();
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(
            store: MemoryStore(),
            loadModels: () async => [],
            appUpdates: controller,
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('ggtts 1.1.5'), findsOneWidget);
      expect(find.text('Build 100100599'), findsOneWidget);
      final daily = find.byKey(const Key('app_update_automatic'));
      expect(tester.widget<SwitchListTile>(daily).value, isFalse);
      await tester.ensureVisible(find.byKey(const Key('app_update_check')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('app_update_check')));
      await tester.pumpAndSettle();
      expect(find.textContaining('ggtts 1.1.6 is available'), findsOneWidget);
      expect(find.byKey(const Key('app_update_check')), findsOneWidget);
      await tester.ensureVisible(find.byKey(const Key('app_update_download')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('app_update_download')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('app_update_install')), findsOneWidget);
      expect(find.textContaining('Confirm the update'), findsOneWidget);
      device.answer!.complete(AppInstallEnd.conflict);
      await tester.pumpAndSettle();
      expect(find.textContaining('Android refused'), findsOneWidget);
      await tester.ensureVisible(daily);
      await tester.pump();
      await tester.tap(daily);
      await tester.pumpAndSettle();
      expect(stored[appUpdateAutomaticPreference], isTrue);
    });

    testWidgets('Settings shows no section without updates', (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(store: MemoryStore(), loadModels: () async => []),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('app_update')), findsNothing);
    });
  });
}
