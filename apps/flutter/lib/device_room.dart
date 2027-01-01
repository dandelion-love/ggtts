import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'l10n/app_localizations.dart';
import 'model_catalog.dart';
import 'model_labels.dart';

/// What the device says is free: storage in a shared model folder, and
/// memory. Each answer is null where the platform cannot say (no handler, a
/// folder the platform cannot measure, an error): the caller then goes on
/// without the check and records that it was skipped.
class DeviceRoom {
  const DeviceRoom({this.channel = const MethodChannel('ggtts/device_room')});
  final MethodChannel channel;

  /// The bytes an app can still write under the shared folder `tree`.
  Future<int?> freeStorage(Uri tree) =>
      _ask('freeStorage', {'tree': tree.toString()});

  /// The memory the system can give out before it starts closing apps.
  Future<int?> availableMemory() => _ask('availableMemory');

  Future<int?> _ask(String method, [Map<String, Object?>? arguments]) async {
    try {
      final value = await channel.invokeMethod<Object?>(method, arguments);
      return value is int && value >= 0 ? value : null;
    } on MissingPluginException {
      return null;
    } on PlatformException {
      return null;
    }
  }
}

/// How a check of free storage or memory ended.
enum RoomCheck {
  /// Nothing was about to be written or loaded, or the need is not stated.
  notNeeded,

  /// The platform's figure covers the need.
  passed,

  /// The platform could not say how much is free; the caller went on.
  skipped,
}

/// A download was refused before it started: the files still to fetch are
/// larger than the folder's free space.
class ModelStorageTooSmall implements Exception {
  const ModelStorageTooSmall(this.neededBytes, this.freeBytes);
  final int neededBytes, freeBytes;

  /// The reader's message, in the English every reader message starts as
  /// ([roomMessage] gives the display language's).
  String get message =>
      'Not enough free storage for this model: it needs '
      '${neededGb(neededBytes)} GB and ${freeGb(freeBytes)} GB is free.';

  @override
  String toString() =>
      'ModelStorageTooSmall: needs $neededBytes bytes, $freeBytes bytes free';
}

/// A need in GB to two places, rounded up, so it never reads as less than it
/// is beside a free figure, which [freeGb] rounds down.
String neededGb(int bytes) =>
    ((bytes / 10000000).ceil() / 100).toStringAsFixed(2);

String freeGb(int bytes) =>
    ((bytes / 10000000).floor() / 100).toStringAsFixed(2);

final _storageTooSmall = RegExp(
  r'^Not enough free storage for this model: it needs ([0-9.]+) GB and '
  r'([0-9.]+) GB is free\.$',
);

/// [ModelStorageTooSmall.message] in the display language; null for any other
/// message.
String? roomMessage(AppLocalizations text, String value) {
  final match = _storageTooSmall.firstMatch(value);
  return match == null
      ? null
      : text.readerStorageTooSmall(match[1]!, match[2]!);
}

/// Whether a load that needs `neededBytes` of memory may go on. With the need
/// or the available memory unknown the check is skipped; with enough memory it
/// passes; otherwise `warn` shows both figures and the reader decides.
Future<(bool, RoomCheck)> memoryAllows({
  required int? neededBytes,
  required Future<int?> Function() available,
  required Future<bool> Function(int neededBytes, int availableBytes) warn,
}) async {
  if (neededBytes == null) return (true, RoomCheck.notNeeded);
  final free = await available();
  if (free == null) return (true, RoomCheck.skipped);
  if (free >= neededBytes) return (true, RoomCheck.passed);
  return (await warn(neededBytes, free), RoomCheck.passed);
}

/// Warn that a model needs more memory than is available, with both figures.
/// True when the reader chooses to load anyway.
Future<bool> confirmLowMemory(
  BuildContext context, {
  required int neededBytes,
  required int availableBytes,
}) async {
  final go = await showDialog<bool>(
    context: context,
    builder: (context) {
      final text = appStrings(context);
      return AlertDialog(
        title: Text(text.readerLowMemoryTitle),
        content: Text(
          text.readerLowMemoryBody(
            neededGb(neededBytes),
            freeGb(availableBytes),
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(text.readerCancel),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(text.readerLowMemoryContinue),
          ),
        ],
      );
    },
  );
  return go ?? false;
}

/// Asks before [bytes] of [model] are downloaded.
Future<bool> confirmModelDownload(
  BuildContext context, {
  required PublishedModel model,
  required int bytes,
}) async {
  final go = await showDialog<bool>(
    context: context,
    builder: (context) {
      final text = appStrings(context);
      return AlertDialog(
        key: const Key('confirm_model_download'),
        title: Text(text.readerChosenModelTitle(model.displayTitle(text))),
        content: Text(
          text.readerChosenModelBody((bytes / 1000000000).toStringAsFixed(2)),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(text.readerNotNow),
          ),
          FilledButton(
            key: const Key('confirm_model_download_button'),
            onPressed: () => Navigator.pop(context, true),
            child: Text(text.readerDownload),
          ),
        ],
      );
    },
  );
  return go ?? false;
}
