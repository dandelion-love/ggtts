import 'package:audioplayers/audioplayers.dart';

/// Exercise the same open, completion and disposal paths as native playback.
class ReplayPlayerFake implements AudioPlayer {
  ReplayPlayerFake({this.playFile, this.ends, this.releasePlayer});

  final Future<void> Function(String)? playFile;
  final Stream<void>? ends;
  final Future<void> Function()? releasePlayer;

  @override
  Stream<void> get onPlayerComplete => ends ?? const Stream<void>.empty();

  @override
  Future<void> play(
    Source source, {
    double? volume,
    double? balance,
    AudioContext? ctx,
    Duration? position,
    PlayerMode? mode,
  }) async {
    await playFile?.call((source as DeviceFileSource).path);
  }

  @override
  Future<void> dispose() async {
    await releasePlayer?.call();
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
