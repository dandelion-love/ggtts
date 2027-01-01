import 'package:flutter/services.dart';

/// Long work as user-visible background work: a foreground service with a
/// progress notification, which keeps the work alive while the reader is in
/// the background. One implementation for every kind of work, each on its own
/// channel and Android service (`BackgroundWorkService`):
/// - a model download, on `ggtts/model_download` (the default);
/// - an audiobook export, on `ggtts/book_export` ([bookExport]);
/// - an update of the app itself, on `ggtts/update_download` ([appUpdate]).
/// Elsewhere, and if the platform refuses, the work runs as before, without it.
class ModelDownloadNotice {
  const ModelDownloadNotice({
    this.channel = const MethodChannel('ggtts/model_download'),
  });
  final MethodChannel channel;

  /// The notice for an audiobook export (#1351).
  static const bookExport = ModelDownloadNotice(
    channel: MethodChannel('ggtts/book_export'),
  );

  /// The notice for an update of the app itself (#1499).
  static const appUpdate = ModelDownloadNotice(
    channel: MethodChannel('ggtts/update_download'),
  );

  /// [title] names the model and [channel] the notification category, both
  /// in the reader's display language.
  Future<void> start(String title, {String? channel}) =>
      _say('start', {'title': title, 'channel': ?channel});

  /// The bar from [received] of [total], under [text] when given (else the
  /// platform's own figures for the kind of work). [paused] is what the
  /// paused notice says if Android's daily limit ends the work now.
  Future<void> progress(
    int received,
    int total, {
    String? text,
    String? paused,
  }) => _say('progress', {
    'received': received,
    'total': total,
    'text': ?text,
    'paused': ?paused,
  });

  /// Hear the platform end the work at its daily limit for background work
  /// ([onTimeout]); null stops listening.
  void listen({void Function()? onTimeout}) {
    channel.setMethodCallHandler(
      onTimeout == null
          ? null
          : (call) async {
              if (call.method == 'timeout') onTimeout();
              return null;
            },
    );
  }

  Future<void> stop() => _say('stop');

  /// After [stop]: a notice that the work is done and waits for the person.
  /// Or, with [failed], that it ended without a result. Tapping it opens the
  /// reader, and [clear] removes it.
  Future<void> finished(String title, String text, {bool failed = false}) =>
      _say('finished', {'title': title, 'text': text, 'failed': failed});

  Future<void> clear() => _say('clear');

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
  void Function()? onTimeout,
}) async {
  if (onTimeout != null) notice.listen(onTimeout: onTimeout);
  await notice.start(title, channel: channel);
  try {
    return await download((received, total) {
      notice.progress(received, total);
    });
  } finally {
    await notice.stop();
    if (onTimeout != null) notice.listen();
  }
}
