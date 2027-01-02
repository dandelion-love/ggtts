import 'dart:async';
import 'dart:convert';
import 'dart:io' show Platform;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'android_shared_model_storage.dart';

/// The app's side of Android's system text-to-speech engine (AppTtsService on
/// the Kotlin side). On other platforms every call does nothing.
class SystemEngine {
  SystemEngine({MethodChannel? channel, bool? android})
    : _channel = channel ?? const MethodChannel('ggtts/system_engine'),
      // The host the app runs on, not defaultTargetPlatform, which widget
      // tests set to Android on any host.
      _android = android ?? (!kIsWeb && Platform.isAndroid);

  final MethodChannel _channel;
  final bool _android;

  /// Save the voice the app just loaded for the system engine. Best effort:
  /// a failure leaves the system engine on the voice it had.
  Future<void> publishVoice(Map<String, Object?> document) async {
    if (!_android) return;
    try {
      await _channel.invokeMethod<bool>('publishVoice', {
        'document': jsonEncode(document),
      });
    } on PlatformException catch (_) {
    } on MissingPluginException catch (_) {}
  }

  /// The app starts a read. False while Android's text-to-speech is reading
  /// with ggtts: the app then refuses the read instead of loading beside it.
  ///
  /// [load] for a model load: it takes its turn like a read, and holds back no
  /// update of the app (#1479).
  Future<bool> readStarted({bool load = false}) async {
    if (!_android) return true;
    try {
      return await _channel.invokeMethod<bool>('readStarted', {'load': load}) ??
          true;
    } on MissingPluginException catch (_) {
      return true;
    }
  }

  /// The read from [readStarted] ended, however it ended.
  Future<void> readEnded({bool load = false}) async {
    if (!_android) return;
    try {
      await _channel.invokeMethod<void>('readEnded', {'load': load});
    } on MissingPluginException catch (_) {}
  }
}

/// The voice a model load hands to Android's text-to-speech, held until the
/// load succeeds: [stage] when the load's files are bound, [commit] once it
/// returned its capabilities, [discard] when a new load starts. A load that
/// fails or is stopped never commits, so the system engine keeps the voice it
/// had.
class SystemVoiceHandoff {
  Map<String, Object?>? _staged;

  /// The voice the load in progress would hand over.
  Map<String, Object?>? get staged => _staged;

  void stage(Map<String, Object?> voice) => _staged = voice;

  void discard() => _staged = null;

  /// Hand the staged voice over, at most once.
  void commit(SystemEngine engine) {
    final voice = _staged;
    _staged = null;
    if (voice != null) unawaited(engine.publishVoice(voice));
  }
}

/// The voice document the system engine loads: the `load` and `render`
/// sections of [document], with each model file named by its shared-folder
/// document ([files]) instead of the descriptor path a read binds it to,
/// since that path is gone once the read's lease is released. Download and
/// offline settings are dropped: the system engine never downloads.
Map<String, Object?> systemEngineVoice(
  Map<String, Object?> document, {
  required String engine,
  required List<SharedModelDocument> files,
  Object? scheduler,
}) {
  final load = Map<String, Object?>.from(document['load'] as Map? ?? {});
  for (final role in ['model', 'codec', 'codec_litert', 'voice']) {
    final value = load[role];
    if (value is String && value.startsWith('/proc/')) load.remove(role);
  }
  load.remove('offline');
  load['engine'] = engine;
  for (final file in files) {
    load[file.role] = file.uri.toString();
  }
  // Android's reads have no options of their own, so the chosen scheduler goes
  // with the voice. The load document has none (#1563).
  final render = {
    ...?(document['render'] as Map?)?.cast<String, Object?>(),
    'scheduler': ?scheduler,
  };
  return {'load': load, if (render.isNotEmpty) 'render': render};
}
