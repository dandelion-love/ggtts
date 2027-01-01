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

  /// The name of the copy in Music/ggtts.
  Future<String> saveToMusic(SavedRead read) async =>
      (await channel.invokeMethod<String>('saveToMusic', _arguments(read)))!;

  Map<String, Object?> _arguments(SavedRead read) => {
    'path': read.audioPath,
    'text': read.text,
  };
}
