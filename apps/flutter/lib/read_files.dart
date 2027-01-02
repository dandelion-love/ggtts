import 'dart:io';

import 'package:flutter/services.dart';

import 'saved_reads.dart';

/// Gives a saved read's audio to another app or to the phone's Music folder
/// (`ReadFiles`, #1543).
class ReadFiles {
  const ReadFiles([this.channel = const MethodChannel('ggtts/read_files')]);
  final MethodChannel channel;

  static ReadFiles? get platform =>
      Platform.isAndroid ? const ReadFiles() : null;

  /// False on an Android that wants a storage permission for it.
  Future<bool> canSaveToMusic() async =>
      await channel.invokeMethod<bool>('canSaveToMusic') ?? false;

  Future<void> share(SavedRead read) =>
      channel.invokeMethod<void>('share', _arguments(read));

  /// [feedback] is the file beside the read's audio (#1546).
  Future<void> shareFeedback(SavedRead read, String feedback) => channel
      .invokeMethod<void>('share', {'path': feedback, 'text': read.text});

  /// The name of the copy in Music/ggtts.
  Future<String> saveToMusic(SavedRead read) async =>
      (await channel.invokeMethod<String>('saveToMusic', _arguments(read)))!;

  Map<String, Object?> _arguments(SavedRead read) => {
    'path': read.audioPath,
    'text': read.text,
  };
}
