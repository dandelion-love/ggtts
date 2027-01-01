// Updates of the reader app itself on Android, from ggtts's GitHub releases.
//
// Nothing here runs unless the person asks: a check happens when they press the
// button, or once a day after they turn that on, and a download only when they
// press Update. The APK is pinned three times: its address must be the release
// asset of this repository, its bytes must match the SHA-256 GitHub lists for
// it, and Android refuses an APK signed with another key.
import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' show AppLifecycleState;

import 'model_download_notice.dart';

const _apkName = 'ggtts-update.apk';
const _releases = 'https://github.com/dandelion-love/ggtts/releases/download';
final appUpdateLatest = Uri.parse(
  'https://api.github.com/repos/dandelion-love/ggtts/releases/latest',
);

/// `reader-ui.json` keys: the daily check is on, and when one last succeeded.
const appUpdateAutomaticPreference = 'app_update_automatic';
const appUpdateCheckedPreference = 'app_update_checked';

/// The newer release a check found ([AppUpdate.toJson]), offered again after a
/// restart without asking GitHub again.
const appUpdateFoundPreference = 'app_update_found';

/// `1.2.3` or `1.2.3-rc.4`, with or without a leading `v`. A release candidate
/// comes before its release.
class AppVersion implements Comparable<AppVersion> {
  const AppVersion(this.major, this.minor, this.patch, [this.candidate]);
  final int major, minor, patch;
  final int? candidate;

  static final _form = RegExp(
    r'^v?(\d{1,6})\.(\d{1,6})\.(\d{1,6})(?:-rc\.(\d{1,6}))?$',
  );

  static AppVersion? tryParse(String? text) {
    final match = text == null ? null : _form.firstMatch(text);
    if (match == null) return null;
    final candidate = match[4];
    return AppVersion(
      int.parse(match[1]!),
      int.parse(match[2]!),
      int.parse(match[3]!),
      candidate == null ? null : int.parse(candidate),
    );
  }

  @override
  int compareTo(AppVersion other) {
    for (final (mine, theirs) in [
      (major, other.major),
      (minor, other.minor),
      (patch, other.patch),
    ]) {
      if (mine != theirs) return mine.compareTo(theirs);
    }
    if (candidate == other.candidate) return 0;
    if (candidate == null) return 1;
    if (other.candidate == null) return -1;
    return candidate!.compareTo(other.candidate!);
  }

  @override
  String toString() =>
      '$major.$minor.$patch${candidate == null ? '' : '-rc.$candidate'}';
}

/// The reader APK of one published release.
class AppUpdate {
  const AppUpdate({
    required this.version,
    required this.url,
    required this.sizeBytes,
    required this.sha256,
  });
  final AppVersion version;
  final Uri url;
  final int sizeBytes;
  final String sha256;

  /// Reads GitHub's `releases/latest` answer. Anything but one published
  /// release with exactly one reader APK, at this repository's own address and
  /// with a SHA-256, is a [FormatException].
  factory AppUpdate.fromRelease(Object? json) {
    if (json is! Map) throw const FormatException('Not a release.');
    final tag = json['tag_name'];
    final version = AppVersion.tryParse(tag is String ? tag : null);
    if (version == null || tag != 'v$version') {
      throw const FormatException('Unexpected release tag.');
    }
    if (json['draft'] != false || json['prerelease'] != false) {
      throw const FormatException('Not a published release.');
    }
    final name = 'ggtts-$tag-flutter-android.apk';
    final assets = json['assets'];
    final found = assets is List
        ? [
            for (final asset in assets)
              if (asset is Map && asset['name'] == name) asset,
          ]
        : const <Map>[];
    if (found.length != 1) {
      throw const FormatException('The release has no single reader APK.');
    }
    final size = found.single['size'];
    final digest = found.single['digest'];
    final address = '$_releases/$tag/$name';
    if (size is! int || size <= 0 || size > maximumBytes) {
      throw const FormatException('Unexpected APK size.');
    }
    if (digest is! String ||
        !RegExp(r'^sha256:[0-9a-f]{64}$').hasMatch(digest)) {
      throw const FormatException('The APK has no SHA-256.');
    }
    if (found.single['browser_download_url'] != address) {
      throw const FormatException('Unexpected APK address.');
    }
    return AppUpdate(
      version: version,
      url: Uri.parse(address),
      sizeBytes: size,
      sha256: digest.substring('sha256:'.length),
    );
  }

  static const maximumBytes = 1000000000;

  Map<String, Object?> toJson() => {
    'version': '$version',
    'size': sizeBytes,
    'sha256': sha256,
  };

  /// What [toJson] wrote, held to the same rules as GitHub's answer. Null for
  /// anything else.
  static AppUpdate? fromStored(Object? stored) {
    if (stored is! Map) return null;
    final tag = 'v${stored['version']}';
    final name = 'ggtts-$tag-flutter-android.apk';
    try {
      return AppUpdate.fromRelease({
        'tag_name': tag,
        'draft': false,
        'prerelease': false,
        'assets': [
          {
            'name': name,
            'size': stored['size'],
            'digest': 'sha256:${stored['sha256']}',
            'browser_download_url': '$_releases/$tag/$name',
          },
        ],
      });
    } on FormatException {
      return null;
    }
  }
}

/// The downloaded bytes are not the ones the release lists.
class AppUpdateMismatch implements Exception {
  const AppUpdateMismatch();
}

class AppUpdateCancelled implements Exception {
  const AppUpdateCancelled();
}

/// Ends a download from outside it.
class AppUpdateCancellation {
  final _done = Completer<void>();
  bool get isCancelled => _done.isCompleted;
  Future<void> get whenCancelled => _done.future;
  void cancel() {
    if (!_done.isCompleted) _done.complete();
  }
}

/// HTTPS, and only GitHub's own hosts: a release asset redirects to one of the
/// `githubusercontent.com` stores.
bool githubReleaseHost(Uri uri) =>
    uri.scheme == 'https' &&
    uri.userInfo.isEmpty &&
    uri.port == 443 &&
    (uri.host == 'github.com' ||
        uri.host == 'api.github.com' ||
        uri.host.endsWith('.githubusercontent.com'));

class _DigestSink implements Sink<Digest> {
  Digest? value;
  @override
  void add(Digest data) => value = data;
  @override
  void close() {}
}

class AppUpdateSource {
  AppUpdateSource({
    Uri? latest,
    this.allowed = githubReleaseHost,
    this.patience = const Duration(seconds: 30),
  }) : _latest = latest ?? appUpdateLatest;

  final Uri _latest;

  /// Which addresses may be opened, checked again at every redirect.
  final bool Function(Uri uri) allowed;

  /// How long to wait for a connection, an answer or the next bytes.
  final Duration patience;

  Future<HttpClientResponse> _open(HttpClient client, Uri uri) async {
    for (var redirects = 0; redirects <= 5; redirects++) {
      if (!allowed(uri)) throw const FormatException('Refused address.');
      final request = await client.getUrl(uri).timeout(patience);
      request.followRedirects = false;
      request.headers
        ..set(HttpHeaders.userAgentHeader, 'ggtts-reader')
        ..set(HttpHeaders.acceptEncodingHeader, 'identity');
      final response = await request.close().timeout(patience);
      if (!response.isRedirect) {
        if (response.statusCode != HttpStatus.ok) {
          throw HttpException('Answer ${response.statusCode}', uri: uri);
        }
        return response;
      }
      final location = response.headers.value(HttpHeaders.locationHeader);
      await response.drain<void>().timeout(patience);
      if (location == null) throw HttpException('No location', uri: uri);
      uri = uri.resolve(location);
    }
    throw HttpException('Too many redirects', uri: uri);
  }

  HttpClient _client() => HttpClient()
    ..autoUncompress = false
    ..connectionTimeout = patience;

  Future<AppUpdate> latest() async {
    final client = _client();
    try {
      final response = await _open(client, _latest);
      final body = BytesBuilder(copy: false);
      await for (final part in response.timeout(patience)) {
        body.add(part);
        if (body.length > 2000000) {
          throw const FormatException('The release answer is too long.');
        }
      }
      return AppUpdate.fromRelease(jsonDecode(utf8.decode(body.takeBytes())));
    } finally {
      client.close(force: true);
    }
  }

  /// Writes the APK to [file], or leaves no file: a cancelled, short, long or
  /// altered download is deleted.
  Future<void> download(
    AppUpdate update,
    File file, {
    required AppUpdateCancellation cancellation,
    required void Function(int received) onReceived,
  }) async {
    if (cancellation.isCancelled) throw const AppUpdateCancelled();
    final client = _client();
    unawaited(
      cancellation.whenCancelled.then((_) => client.close(force: true)),
    );
    RandomAccessFile? output;
    var kept = false;
    try {
      final response = await _open(client, update.url);
      await file.parent.create(recursive: true);
      output = await file.open(mode: FileMode.write);
      final digest = _DigestSink();
      final hash = sha256.startChunkedConversion(digest);
      var received = 0;
      await for (final part in response.timeout(patience)) {
        if (cancellation.isCancelled) throw const AppUpdateCancelled();
        received += part.length;
        if (received > update.sizeBytes) throw const AppUpdateMismatch();
        hash.add(part);
        await output.writeFrom(part);
        onReceived(received);
      }
      hash.close();
      if (cancellation.isCancelled) throw const AppUpdateCancelled();
      if (received != update.sizeBytes ||
          digest.value.toString() != update.sha256) {
        throw const AppUpdateMismatch();
      }
      await output.flush();
      kept = true;
    } catch (_) {
      if (cancellation.isCancelled) throw const AppUpdateCancelled();
      rethrow;
    } finally {
      client.close(force: true);
      try {
        await output?.close();
        if (!kept && await file.exists()) await file.delete();
      } on FileSystemException {
        // The next start clears the folder.
      }
    }
  }
}

/// What Android says of the installed app.
typedef AppInstallation = ({
  String? version,
  String? build,

  /// This is the published app, which a release APK can replace: not a debug
  /// build or one under another application id.
  bool updatable,

  /// The person lets ggtts install apps.
  bool mayInstall,
});

/// How an install that did not replace the app ended. A successful one ends
/// this process, so it is never reported.
enum AppInstallEnd { cancelled, busy, conflict, storage, unverified, failed }

/// The ggtts/app_update channel (AppUpdater.kt).
class AppUpdateDevice {
  const AppUpdateDevice({
    this.channel = const MethodChannel('ggtts/app_update'),
  });
  final MethodChannel channel;

  Future<AppInstallation> installation() async {
    final info = await channel.invokeMapMethod<String, Object?>('info');
    return (
      version: info?['version'] as String?,
      build: info?['build'] as String?,
      updatable: info?['updatable'] == true,
      mayInstall: info?['may_install'] == true,
    );
  }

  /// Opens Android's "Install unknown apps" page for ggtts.
  Future<void> askToInstall() => channel.invokeMethod<void>('ask');

  /// Copies the APK to Android's installer and checks it again on the way.
  /// Null once it is ready to [commit].
  Future<AppInstallEnd?> prepare(File file, AppUpdate update) async {
    final end = await channel.invokeMethod<String>('prepare', {
      'path': file.path,
      'size': update.sizeBytes,
      'sha256': update.sha256,
    });
    return end == 'ready' ? null : _end(end);
  }

  /// Hands the copy to Android, which asks the person to confirm.
  Future<AppInstallEnd> commit() async =>
      _end(await channel.invokeMethod<String>('commit'));

  /// Drops a copy that is not going to be committed, and any an earlier run
  /// left with Android's installer.
  Future<void> discard() => channel.invokeMethod<void>('discard');

  static AppInstallEnd _end(String? name) =>
      AppInstallEnd.values.asNameMap()[name] ?? AppInstallEnd.failed;
}

enum AppUpdatePhase {
  idle,
  checking,

  /// A check found nothing newer.
  current,
  available,
  downloading,

  /// Downloaded and verified, waiting for the person or for a read to end.
  ready,

  /// Being copied to Android's installer.
  preparing,

  /// Android asks the person to confirm.
  installing,
}

enum AppUpdateProblem {
  check,
  download,
  unverified,
  storage,
  busy,
  permission,
  conflict,
  install,
}

/// Whether the app is on the screen. Inactive is too: a system dialog or the
/// notification shade takes the focus for a moment.
bool appOnScreen(AppLifecycleState? state) =>
    state == AppLifecycleState.resumed || state == AppLifecycleState.inactive;

/// Names in the device log what held an update back, which the page cannot
/// tell apart (#1479).
void logUpdateHeld(String by) => debugPrint('ggtts-update held_by=$by');

/// The notification's title while an update downloads, its category in
/// Android's settings, and its text once the update waits to be installed or
/// the download has failed.
typedef AppUpdateWords = ({
  String title,
  String channel,
  String ready,
  String failed,
});

/// The app's update state, held by the reader so that a download goes on when
/// Settings closes.
class AppUpdateController extends ChangeNotifier {
  AppUpdateController({
    required this.folder,
    required this.mayInterrupt,
    AppUpdateSource? source,
    this.device = const AppUpdateDevice(),
    this.notice,
    this.words,
    DateTime Function()? now,
  }) : _source = source ?? AppUpdateSource(),
       _now = now ?? DateTime.now;

  /// The app's private folder for the APK. AppUpdater.kt installs from no other.
  final Future<Directory> Function() folder;

  /// Whether the app may be replaced now: Settings is open and on the screen,
  /// and nothing is read, played, rendered or downloaded.
  final bool Function() mayInterrupt;
  final AppUpdateDevice device;

  /// Keeps the download alive in the background, with its progress in a
  /// notification. Null where nothing has to.
  final ModelDownloadNotice? notice;

  /// What [notice] says of an update, in the display language.
  final AppUpdateWords Function(AppUpdate update)? words;
  final AppUpdateSource _source;
  final DateTime Function() _now;

  AppUpdatePhase _phase = AppUpdatePhase.idle;
  AppUpdatePhase get phase => _phase;
  AppUpdateProblem? _problem;
  AppUpdateProblem? get problem => _problem;
  AppVersion? _installed;
  AppVersion? get installed => _installed;
  String? _build;

  /// The installed build number, which Android orders versions by.
  String? get build => _build;
  AppUpdate? _update;

  /// A release newer than the installed one, once a check has found it.
  AppUpdate? get update => _update;
  int _received = 0;
  int get received => _received;
  bool _automatic = false;
  bool get automatic => _automatic;
  bool _updatable = false;

  /// Whether this app can be updated here at all. False hides the section.
  bool get updatable => _updatable;

  Future<void> Function(Map<String, Object?> patch)? _save;
  AppUpdateCancellation? _cancellation;
  File? _apk;
  bool _disposed = false;

  void _set(AppUpdatePhase phase, [AppUpdateProblem? problem]) {
    if (_disposed) return;
    _phase = phase;
    _problem = problem;
    notifyListeners();
  }

  /// Reads the installed version and the stored choice, clears what an earlier
  /// run left, and makes the daily check when it is on and due.
  Future<void> start({
    required Future<Map<String, Object?>> Function() load,
    required Future<void> Function(Map<String, Object?> patch) save,
  }) async {
    _save = save;
    try {
      final app = await device.installation();
      _installed = AppVersion.tryParse(app.version);
      _build = app.build;
      _updatable = app.updatable && _installed != null;
    } on PlatformException {
      return;
    } on MissingPluginException {
      return;
    }
    if (!_updatable || _disposed) return;
    // An earlier run's, if the app ended without a word.
    await notice?.stop();
    await notice?.clear();
    var stored = const <String, Object?>{};
    try {
      stored = await load();
    } catch (_) {
      // Unreadable preferences leave the daily check off.
    }
    if (_disposed) return;
    _automatic = stored[appUpdateAutomaticPreference] == true;
    final found = AppUpdate.fromStored(stored[appUpdateFoundPreference]);
    final newer = found != null && found.version.compareTo(_installed!) > 0
        ? found
        : null;
    final apk = await _leftover(newer);
    if (_disposed) return;
    if (_phase == AppUpdatePhase.idle && newer != null) {
      _update = newer;
      _apk = apk;
      _phase = apk == null ? AppUpdatePhase.available : AppUpdatePhase.ready;
    }
    notifyListeners();
    if (_automatic && _due(stored[appUpdateCheckedPreference])) {
      await check(quiet: true);
    }
  }

  /// The whole APK of [update] that an earlier run downloaded: Android may end
  /// the app in the background before the person returns to install it. It is
  /// verified again on its way to the installer. Anything else is deleted.
  Future<File?> _leftover(AppUpdate? update) async {
    try {
      final left = await folder();
      await device.discard();
      final apk = File('${left.path}/$_apkName');
      if (update != null &&
          await apk.exists() &&
          await apk.length() == update.sizeBytes) {
        return apk;
      }
      if (await left.exists()) await left.delete(recursive: true);
    } catch (_) {
      // Android clears the cache folder itself when it needs room.
    }
    return null;
  }

  Future<void> _dropApk() async {
    final apk = _apk;
    _apk = null;
    try {
      await notice?.clear();
      if (apk != null && await apk.exists()) await apk.delete();
    } on FileSystemException {
      // The next download writes over it.
    }
  }

  /// Says in a notification what the person, who is not looking at Settings,
  /// has to do next.
  Future<void> _tell(AppUpdate update, {bool failed = false}) async {
    final words = this.words?.call(update);
    if (_disposed || words == null) return;
    await notice?.finished(
      words.title,
      failed ? words.failed : words.ready,
      failed: failed,
    );
  }

  bool _due(Object? checked) {
    final last = checked is String ? DateTime.tryParse(checked) : null;
    if (last == null) return true;
    final since = _now().difference(last);
    // A clock set back since the last check must not put the next one off.
    return since.isNegative || since >= const Duration(days: 1);
  }

  Future<void> setAutomatic(bool value) async {
    _automatic = value;
    notifyListeners();
    try {
      await _save?.call({appUpdateAutomaticPreference: value});
    } catch (_) {
      // The choice holds for this session only.
    }
    if (value && !_disposed && _update == null) await check(quiet: true);
  }

  /// Asks GitHub for the latest release. A [quiet] check that fails says
  /// nothing: nobody pressed a button.
  Future<void> check({bool quiet = false}) async {
    final installed = _installed;
    if (!_updatable ||
        installed == null ||
        !const {
          AppUpdatePhase.idle,
          AppUpdatePhase.current,
          AppUpdatePhase.available,
          AppUpdatePhase.ready,
        }.contains(_phase)) {
      return;
    }
    // A downloaded update stays ready unless there is a newer one.
    final ready = _phase == AppUpdatePhase.ready ? _update : null;
    _set(AppUpdatePhase.checking);
    try {
      final latest = await _source.latest();
      if (_disposed) return;
      final same =
          ready != null &&
          latest.version.compareTo(ready.version) == 0 &&
          latest.sha256 == ready.sha256;
      _update = latest.version.compareTo(installed) > 0 ? latest : null;
      if (ready != null && !same) await _dropApk();
      if (_disposed) return;
      _set(
        same
            ? AppUpdatePhase.ready
            : _update == null
            ? AppUpdatePhase.current
            : AppUpdatePhase.available,
      );
    } catch (_) {
      _set(
        ready != null
            ? AppUpdatePhase.ready
            : _update == null
            ? AppUpdatePhase.idle
            : AppUpdatePhase.available,
        quiet ? null : AppUpdateProblem.check,
      );
      return;
    }
    try {
      await _save?.call({
        appUpdateCheckedPreference: _now().toUtc().toIso8601String(),
        appUpdateFoundPreference: _update?.toJson(),
      });
    } catch (_) {
      // The next start checks again.
    }
  }

  /// Update: download, verify, then hand the APK to Android. If a read has
  /// started meanwhile, it stays [AppUpdatePhase.ready] until asked again.
  Future<void> download() async {
    final update = _update;
    if (update == null || _phase != AppUpdatePhase.available) return;
    // Leave this phase before the first wait, so a second press does nothing.
    _received = 0;
    _set(AppUpdatePhase.downloading);
    // Asked before the download, so 200 MB are not fetched for nothing.
    if (!await _permitted()) {
      _set(AppUpdatePhase.available, AppUpdateProblem.permission);
      return;
    }
    if (_disposed) return;
    final cancellation = _cancellation = AppUpdateCancellation();
    final words = this.words?.call(update);
    var percent = 0;
    await notice?.start(
      words?.title ?? 'ggtts ${update.version}',
      channel: words?.channel,
    );
    try {
      final apk = File('${(await folder()).path}/$_apkName');
      await _source.download(
        update,
        apk,
        cancellation: cancellation,
        onReceived: (bytes) {
          _received = bytes;
          final now = bytes * 100 ~/ update.sizeBytes;
          if (now == percent || _disposed) return;
          percent = now;
          notice?.progress(bytes, update.sizeBytes);
          notifyListeners();
        },
      );
      _apk = apk;
    } on AppUpdateCancelled {
      _set(AppUpdatePhase.available);
      return;
    } on AppUpdateMismatch {
      _set(AppUpdatePhase.available, AppUpdateProblem.unverified);
      return;
    } on FileSystemException catch (error) {
      const noSpace = 28; // ENOSPC
      _set(
        AppUpdatePhase.available,
        error.osError?.errorCode == noSpace
            ? AppUpdateProblem.storage
            : AppUpdateProblem.download,
      );
      return;
    } catch (_) {
      _set(AppUpdatePhase.available, AppUpdateProblem.download);
      return;
    } finally {
      _cancellation = null;
      await notice?.stop();
      if (!_disposed && _problem != null && !mayInterrupt()) {
        await _tell(update, failed: true);
      }
    }
    _set(AppUpdatePhase.ready);
    if (_disposed) return;
    if (mayInterrupt()) {
      await install();
    } else {
      await _tell(update);
    }
  }

  void cancelDownload() => _cancellation?.cancel();

  Future<bool> _permitted() async {
    try {
      return (await device.installation()).mayInstall;
    } catch (_) {
      return false;
    }
  }

  Future<void> askToInstall() async {
    try {
      await device.askToInstall();
      if (_problem == AppUpdateProblem.permission) _set(_phase);
    } catch (_) {
      _set(_phase, AppUpdateProblem.install);
    }
  }

  int _installs = 0;

  /// Copies the APK to Android's installer, then has Android ask the person.
  /// The copy takes a while, so whether the app may be interrupted is asked
  /// again after it. Pressing Install again while Android's question is out of
  /// sight asks again; the earlier call then ends and changes nothing here.
  Future<void> install() async {
    final update = _update, apk = _apk;
    if (update == null ||
        apk == null ||
        (_phase != AppUpdatePhase.ready &&
            _phase != AppUpdatePhase.installing)) {
      return;
    }
    if (!mayInterrupt()) {
      _set(AppUpdatePhase.ready, AppUpdateProblem.busy);
      return;
    }
    final mine = ++_installs;
    _set(AppUpdatePhase.preparing);
    await notice?.clear();
    if (!await _permitted()) {
      _set(AppUpdatePhase.ready, AppUpdateProblem.permission);
      return;
    }
    AppInstallEnd? end;
    try {
      end = await device.prepare(apk, update);
      if (_disposed) return;
      if (end == null) {
        if (mayInterrupt()) {
          _set(AppUpdatePhase.installing);
          end = await device.commit();
          if (end == AppInstallEnd.busy) logUpdateHeld('android_read_gate');
        } else {
          end = AppInstallEnd.busy;
          await device.discard();
        }
      }
    } catch (_) {
      end = AppInstallEnd.failed;
    }
    if (mine != _installs) return;
    switch (end) {
      case AppInstallEnd.cancelled:
        _set(AppUpdatePhase.ready);
      case AppInstallEnd.busy:
        _set(AppUpdatePhase.ready, AppUpdateProblem.busy);
        if (!mayInterrupt()) await _tell(update);
      case AppInstallEnd.storage:
        _set(AppUpdatePhase.ready, AppUpdateProblem.storage);
      case AppInstallEnd.failed:
        _set(AppUpdatePhase.ready, AppUpdateProblem.install);
      case AppInstallEnd.conflict:
        // The same file would be refused again.
        await _dropApk();
        _set(AppUpdatePhase.available, AppUpdateProblem.conflict);
      case AppInstallEnd.unverified:
        // The file changed or went after it was verified: fetch it again.
        _set(AppUpdatePhase.available, AppUpdateProblem.unverified);
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _cancellation?.cancel();
    super.dispose();
  }
}
