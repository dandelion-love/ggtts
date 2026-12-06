import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'android_shared_model_storage.dart';

/// The app's side of Android's system text-to-speech engine (AppTtsService on
/// the Kotlin side). On other platforms every call does nothing.
class SystemEngine {
  SystemEngine({MethodChannel? channel, bool? android})
    : _channel = channel ?? const MethodChannel('ggtts/system_engine'),
      _android = android ?? defaultTargetPlatform == TargetPlatform.android;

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
  Future<bool> readStarted() async {
    if (!_android) return true;
    try {
      return await _channel.invokeMethod<bool>('readStarted') ?? true;
    } on MissingPluginException catch (_) {
      return true;
    }
  }

  /// The read from [readStarted] ended, however it ended.
  Future<void> readEnded() async {
    if (!_android) return;
    try {
      await _channel.invokeMethod<void>('readEnded');
    } on MissingPluginException catch (_) {}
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
  return {
    'load': load,
    if (document['render'] is Map)
      'render': Map<String, Object?>.from(document['render'] as Map),
  };
}
