import 'package:flutter/services.dart';

/// A model download as user-visible background work, on the
/// `ggtts/model_download` channel (Android's `ModelDownloadService`): a
/// foreground service with a progress notification, which keeps the download's
/// connection alive while the reader is in the background. Elsewhere, and if
/// the platform refuses, the download runs as before, without it.
class ModelDownloadNotice {
  const ModelDownloadNotice({
    this.channel = const MethodChannel('ggtts/model_download'),
  });
  final MethodChannel channel;

  /// [title] names the model and [channel] the notification category, both
  /// in the reader's display language.
  Future<void> start(String title, {String? channel}) =>
      _say('start', {'title': title, 'channel': ?channel});

  Future<void> progress(int received, int total) =>
      _say('progress', {'received': received, 'total': total});

  Future<void> stop() => _say('stop');

  Future<void> _say(String method, [Map<String, Object?>? arguments]) async {
    try {
      await channel.invokeMethod<void>(method, arguments);
    } on MissingPluginException {
      // Not Android: nothing keeps a download alive, and nothing needs to.
    } on PlatformException {
      // The notification failed; the download goes on without it.
    }
  }
}

/// Run [download] as user-visible background work: [notice] starts before it,
/// and stops after it however it ends (finished, cancelled or failed).
/// Progress goes through the `onProgress` the download is given.
Future<T> withModelDownloadNotice<T>(
  ModelDownloadNotice notice,
  String title,
  Future<T> Function(void Function(int received, int total) onProgress)
  download, {
  String? channel,
}) async {
  await notice.start(title, channel: channel);
  try {
    return await download((received, total) {
      notice.progress(received, total);
    });
  } finally {
    await notice.stop();
  }
}
