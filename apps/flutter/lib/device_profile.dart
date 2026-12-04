import 'model_catalog.dart';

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
}
