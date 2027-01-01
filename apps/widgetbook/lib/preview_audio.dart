import 'dart:async';

import 'package:ggtts_app/completed_read_player.dart';

/// A 20-second silent clip. One ticker drives position and completion events.
class PreviewAudio implements CompletedReadAudio {
  PreviewAudio({required this.failOpen});

  static const length = Duration(seconds: 20);
  static const _step = Duration(milliseconds: 250);

  final bool failOpen;
  final _positions = StreamController<Duration>.broadcast();
  final _completions = StreamController<void>.broadcast();
  Duration _position = Duration.zero;
  Timer? _timer;

  @override
  Stream<Duration> get positions => _positions.stream;

  @override
  Stream<void> get completions => _completions.stream;

  @override
  Future<Duration> position() async => _position;

  @override
  Future<Duration> open(String path) async {
    if (failOpen) throw StateError('Simulated audio open failure');
    return length;
  }

  @override
  Future<void> resume() async {
    _timer ??= Timer.periodic(_step, (_) {
      _position += _step;
      if (_position >= length) {
        _position = length;
        _timer?.cancel();
        _timer = null;
        _completions.add(null);
      }
      _positions.add(_position);
    });
  }

  @override
  Future<void> pause() async {
    _timer?.cancel();
    _timer = null;
  }

  @override
  Future<void> seek(Duration position) async {
    _position = position;
  }

  @override
  Future<void> dispose() async {
    await pause();
    await Future.wait([_positions.close(), _completions.close()]);
  }
}
