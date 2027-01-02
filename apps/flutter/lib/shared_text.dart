import 'dart:io';

import 'package:flutter/services.dart';

/// Another app's text was not taken: `too_long`, `not_text`, `empty` or
/// `unavailable`.
class SharedTextRefused implements Exception {
  const SharedTextRefused(this.reason);
  final String reason;
}

abstract interface class SharedTextInbox {
  Future<String?> take();
  void onAvailable(void Function()? callback);
  void close();
}

class AndroidSharedTextInbox implements SharedTextInbox {
  static const _channel = MethodChannel('ggtts/shared_text');
  void Function()? _callback;

  @override
  void onAvailable(void Function()? callback) {
    _callback = callback;
    _channel.setMethodCallHandler((call) async {
      if (call.method == 'available') _callback?.call();
    });
  }

  @override
  Future<String?> take() async {
    try {
      return await _channel.invokeMethod<String>('take');
    } on PlatformException catch (error) {
      throw SharedTextRefused(error.code);
    }
  }

  @override
  void close() {
    _callback = null;
    _channel.setMethodCallHandler(null);
  }
}

SharedTextInbox? platformSharedTextInbox() =>
    Platform.isAndroid ? AndroidSharedTextInbox() : null;
