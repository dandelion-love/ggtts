import 'dart:async';
import 'dart:io';

import 'model_catalog.dart';
import 'verified_model_transfer.dart';

/// The device profile ggtts's configure step picked for this install (#830):
/// its name, how it was picked, and the release files it renders with, by
/// role. The library decides all of it (`ggtts_configure`); the app only keeps
/// the report so it knows which optional files an install fetches.
class DeviceProfile {
  const DeviceProfile({
    required this.name,
    required this.pickedBy,
    required this.roles,
    required this.report,
  });

  final String name;

  /// `auto` (from the device) or `named`.
  final String pickedBy;

  /// The roles of the files the profile renders with (`talker`, `codec`, and
  /// `codec_litert` on a device that decodes on the GPU).
  final Set<String> roles;

  /// The configure report as the library returned it.
  final Map<String, Object?> report;

  /// A configure report (`ggtts-profile/1`), or null when it is not one.
  static DeviceProfile? fromReport(Object? report) {
    if (report is! Map ||
        report['format'] != 'ggtts-profile/1' ||
        report['profile'] is! String ||
        report['files'] is! List) {
      return null;
    }
    final roles = <String>{};
    for (final file in report['files'] as List) {
      if (file is! Map || file['role'] is! String) return null;
      roles.add(file['role'] as String);
    }
    return DeviceProfile(
      name: report['profile'] as String,
      pickedBy: report['picked_by'] is String
          ? report['picked_by'] as String
          : 'auto',
      roles: Set.unmodifiable(roles),
      report: Map<String, Object?>.from(report),
    );
  }

  /// Whether an install for this profile fetches `file`: every required file,
  /// and an optional one (the codec's LiteRT export) only when the profile
  /// renders with it.
  bool wants(PublishedModelFile file) =>
      !file.optional || roles.contains(file.role);

  /// The bytes installing `model` downloads for this profile.
  int installBytes(PublishedModel model) =>
      model.sizeBytes +
      (model.files ?? const <PublishedModelFile>[])
          .where((f) => f.optional && wants(f))
          .fold<int>(0, (sum, f) => sum + f.sizeBytes);

  /// `android-gpu (auto)`.
  String get summary => '$name ($pickedBy)';

  /// The files configure fetched into the library's cache, by role.
  List<String> get fetched => [
    for (final file in report['files'] as List)
      if (file is Map && file['fetched'] == true) file['role'] as String,
  ];
}

/// The one place a shared-folder install decides which optional files it
/// fetches and which it offers (#830), so the two never disagree. An optional
/// file is never fetched nor offered when the user's load cannot render with
/// it: another codec runtime chosen (`usedBy`), or their own LiteRT export.
/// Past that the profile decides; with no profile (configure failed or the
/// library is older) the install fetches it only when the user asked for it.
class SharedInstallPlan {
  const SharedInstallPlan(this.profile, this.load, {this.update = false});

  final DeviceProfile? profile;
  final Map load;

  /// An update of a release (#1428) fetches what its offer states, the files a
  /// load needs, and no optional one. The faster-decoder offer stays its own.
  final bool update;

  bool _usable(PublishedModelFile file) =>
      file.usedBy(load) &&
      !(file.role == 'codec_litert' && load['codec_litert'] != null);

  /// Whether the install fetches `file`; `asked` is the user pressing the
  /// faster-decoder offer.
  bool fetches(PublishedModelFile file, {required bool asked}) =>
      !file.optional ||
      (!update && _usable(file) && (profile?.wants(file) ?? asked));

  /// Whether the faster-decoder offer counts `file` while it is missing.
  bool offers(PublishedModelFile file) =>
      file.optional && _usable(file) && (profile?.wants(file) ?? true);
}

/// Whether "Optimize for this device" can change a shared-folder install of
/// `model` (#1301): the release's catalog lists a device-specific file (an
/// optional one, such as the codec's LiteRT export) that `load` can use and
/// `profile` renders with, or any such file while no profile is known yet.
/// Read from the catalog, never from the engine's name: a release with no
/// such file (VoxCPM2, Kitten-TTS 2 today) has nothing to set up.
bool optimizeCanApply(PublishedModel? model, Map load, DeviceProfile? profile) {
  final plan = SharedInstallPlan(profile, load);
  return model?.files?.any(plan.offers) ?? false;
}

/// Why "Optimize for this device" failed (#1301).
enum OptimizeFailure {
  /// The release has no file for the device's profile.
  noFile,

  /// A download did not complete.
  download,

  /// A downloaded file did not match the release's size and SHA-256.
  checksum,

  /// Anything else: the profile could not be picked.
  other,
}

/// The reason `error` names, read from its type and, for errors that cross
/// the engine or the platform as text, from the engine's and the app's own
/// wording.
OptimizeFailure optimizeFailureOf(Object? error) {
  if (error == null) return OptimizeFailure.other;
  final text = '$error';
  if (text.contains('SHA-256') ||
      text.contains('sha256 mismatch') ||
      text.contains('does not match its catalog')) {
    return OptimizeFailure.checksum;
  }
  if (error is ModelDownloadInterrupted ||
      error is HttpException ||
      error is SocketException ||
      error is HandshakeException ||
      error is TimeoutException ||
      RegExp(r'\bdownload', caseSensitive: false).hasMatch(text)) {
    return OptimizeFailure.download;
  }
  return OptimizeFailure.other;
}

/// What "Optimize for this device" says when it finishes: the profile, then
/// what it fetched or that the install already had everything; or why it
/// failed, from `error` (#1301). `deviceFile` false: the profile was picked
/// and the release has no file for it.
String optimizeNote(
  DeviceProfile? profile,
  List<String> fetched, {
  Object? error,
  bool deviceFile = true,
}) {
  if (profile == null || error != null) {
    return switch (optimizeFailureOf(error)) {
      OptimizeFailure.download => 'Could not set up for this device: a download failed. The install is unchanged.',
      OptimizeFailure.checksum => 'Could not set up for this device: a downloaded file did not match the release. The install is unchanged.',
      _ => 'Could not set up for this device; the install is unchanged.',
    };
  }
  if (!deviceFile && fetched.isEmpty) {
    return 'Set up for ${profile.summary}; this release has no file for this device.';
  }
  return fetched.isEmpty
      ? 'Set up for ${profile.summary}; nothing to fetch.'
      : 'Set up for ${profile.summary}; fetched ${fetched.join(', ')}.';
}
