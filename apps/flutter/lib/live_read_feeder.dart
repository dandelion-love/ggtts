// Moving inside a live read (#1396).
//
// While a read is being made, the worker pushes each piece straight into the
// output, so what has played is gone. The read is also written to its
// staging FLAC as it is made. After a move, this feeder becomes the output's
// only producer: it takes the output from the read ([ProducerHandover]),
// flushes what was queued, and plays from the move's position. Whole frames
// come from the staging file; the samples the writer still holds (under one
// frame) come from the pieces the worker forwards. Generation keeps running
// and keeps writing the file; nothing here writes it.
//
// Reads that never move are unchanged: until the first move the feeder only
// keeps the unwritten tail, and the worker pushes as before.
import 'dart:async';
import 'dart:io';
import 'dart:isolate';
import 'dart:math' as math;
import 'dart:typed_data';

import 'flac.dart';
import 'pcm_queue.dart';
import 'playback_session.dart';

/// The output a feeder drives: the read's [ReadPlayback], seen through the
/// two capabilities a move needs.
abstract interface class LiveFeedOutput {
  /// See [ProducerHandover.takeProducer].
  int takeProducer();

  /// See [FlushablePlayback.flush].
  int flush();

  /// See [ProducerHandover.pushAs]: samples accepted (0 when full), or -2
  /// paused, -3 stopped or failed, or [producerReplaced]. Never waits.
  int pushAs(int producer, Float32List samples);

  /// 1 playing, 2 paused, 3 stopped, negative if failed or unavailable.
  int state();

  /// The frames pushed into this output so far: before any move, where the
  /// read's next sample would play.
  int pushed();

  /// Whether everything pushed has played, or the output has stopped.
  bool drained();

  /// A count that grows while the output plays: frames presented on Android,
  /// frames taken from the queue on desktop.
  int progress();

  /// [progress] as the read last checked it, without asking the device:
  /// negative if unknown. Only for answering where playback is (#1397).
  int lastProgress();

  /// Stops the output, as Stop does. 0 on success, negative if it cannot.
  int stop();

  /// See [StartThresholdPlayback.startFrames]: frames the output needs after
  /// a flush before it plays; 0 at once, negative if unknown.
  int startFrames();
}

/// How a feeder's wait for the end of a read ended.
typedef FeederEnd = ({bool taken, bool stalled, String? failure});

/// Ends the wait for the end of a read when playback stops moving while the
/// output says it is playing, so a stalled output cannot hold the read
/// forever. The worker's own drain then reports the stall.
class EndWatch {
  EndWatch({this.limit = const Duration(seconds: 30)});
  final Duration limit;
  int? _last;
  Duration? _since;

  /// Whether the output has been playing with no progress for [limit].
  bool stalled(int state, int progress, Duration now) {
    if (state != 1 || progress != _last) {
      _last = progress;
      _since = now;
      return false;
    }
    return now - _since! >= limit;
  }

  /// Starts the limit again: the output had nothing left to play, so not
  /// moving was waiting, not a stall.
  void reset() => _last = null;
}

/// A [ReadPlayback] that can hand its output to a feeder, or null.
LiveFeedOutput? liveFeedOutput(ReadPlayback audio) {
  if (audio is! ProducerHandover || audio is! FlushablePlayback) return null;
  final handover = audio as ProducerHandover;
  final flushable = audio as FlushablePlayback;
  if (!handover.supportsHandover || !flushable.supportsFlush) return null;
  if (!audio.usesPresentationTracking &&
      (audio is! PlaybackHandoffSource ||
          !(audio as PlaybackHandoffSource).supportsHandoff)) {
    return null;
  }
  return _PlaybackFeedOutput(audio, handover, flushable);
}

class _PlaybackFeedOutput implements LiveFeedOutput {
  _PlaybackFeedOutput(this._audio, this._handover, this._flushable);
  final ReadPlayback _audio;
  final ProducerHandover _handover;
  final FlushablePlayback _flushable;
  @override
  int state() {
    try {
      return _audio.state();
    } catch (_) {
      return -1; // Android reports an interruption by throwing.
    }
  }

  @override
  int pushed() => _audio.usesPresentationTracking
      ? _audio.submitted()
      : (_audio as PlaybackHandoffSource).handedOffFrames() +
            _audio.queuedFrames();

  @override
  int progress() => _audio.usesPresentationTracking
      ? _audio.head()
      : (_audio as PlaybackHandoffSource).handedOffFrames();

  @override
  int lastProgress() {
    if (!_audio.usesPresentationTracking) return progress();
    return _audio is LastHeadPlayback
        ? (_audio as LastHeadPlayback).lastHead()
        : -1;
  }

  @override
  bool drained() {
    final current = state();
    if (current == 3 || current < 0) return true;
    return _audio.usesPresentationTracking
        ? _audio.head() >= _audio.submitted()
        : _audio.queuedFrames() == 0;
  }

  @override
  int stop() =>
      _audio is StoppablePlayback ? (_audio as StoppablePlayback).stop() : -1;

  @override
  int startFrames() => _audio is StartThresholdPlayback
      ? (_audio as StartThresholdPlayback).startFrames()
      : -1;

  @override
  int takeProducer() => _handover.takeProducer();
  @override
  int flush() => _flushable.flush();
  @override
  int pushAs(int producer, Float32List samples) =>
      _handover.pushAs(producer, samples);
}

/// The staging file, as the feeder reads it: [GrowingFlacReader].
abstract interface class LiveFeedFile {
  /// The staging FLAC [file], through its own read-only handle.
  factory LiveFeedFile.flac(File file) => _ReaderFile(GrowingFlacReader(file));

  /// Up to [count] samples from [from], in whole frames on file.
  Int16List read(int from, int count);

  /// Samples per second, once the writer has written its header; else 0.
  int get rate;
  void close();
}

class _ReaderFile implements LiveFeedFile {
  _ReaderFile(this._reader);
  final GrowingFlacReader _reader;
  @override
  Int16List read(int from, int count) => _reader.read(from, count);
  @override
  int get rate => _reader.rate ?? 0;
  @override
  void close() => _reader.close();
}

/// Why [LiveReadFeeder.pump] stopped pushing.
enum FeedState {
  /// Not moved yet: the read pushes its own audio.
  idle,

  /// The output is full; pump again shortly.
  full,

  /// Paused; pump again shortly.
  paused,

  /// Caught up with generation; pump on the next piece.
  waiting,

  /// Everything generated is pushed and the read has ended, or the output
  /// was stopped or failed.
  done,
}

/// Where a move put the listener.
class LiveMove {
  const LiveMove(
    this.sample,
    this.outputFrames, {
    this.generationEnded = false,
    this.generated = 0,
  });

  /// The samples generated by the time of the move.
  final int generated;

  /// Whether generation had ended at the move, so forward reached the end.
  final bool generationEnded;

  /// The stream sample the output plays next.
  final int sample;

  /// The output's frame count at the move ([FlushablePlayback.flush]): the
  /// stream position is [sample] plus the output frames played since.
  final int outputFrames;
}

/// The feeder's state, without isolates: see the file comment.
class LiveReadFeeder {
  LiveReadFeeder(this.output, this.file, {this.maxChunk = 2048});

  final LiveFeedOutput output;
  final LiveFeedFile file;
  final int maxChunk;

  static const _block = 4096;

  // The samples generated but maybe not yet in a whole frame on file: from
  // [_tailStart], the start of the frame the writer is filling, to
  // [_generated]. Under one frame once each piece is taken in.
  final _tail = <int>[];
  int _tailStart = 0, _generated = 0;
  bool _ended = false, _stopped = false, _padded = false;
  int? _producer;
  LiveMove? _base;
  int _at = 0;

  /// Samples generated so far.
  int get generated => _generated;

  /// The unwritten samples held; never more than one frame (AC5).
  int get heldSamples => _tail.length;

  /// Whether generation has ended.
  bool get ended => _ended;

  /// Whether a move has taken the output from the read.
  bool get active => _producer != null;

  /// The next stream sample to push, once [active].
  int get position => _at;

  /// The furthest a move may reach: the newest whole frame, or the end once
  /// the read has ended.
  int get limit => _ended ? _generated : (_generated ~/ _block) * _block;

  /// A piece the read generated, in order, after it was written to the file.
  /// Its samples are quantized as [FlacWriter] writes them, so the tail and
  /// the file play the same audio.
  void piece(Float32List samples) {
    for (final x in samples) {
      _tail.add((x.clamp(-1.0, 1.0) * 32767).round());
    }
    _generated += samples.length;
    final keepFrom = (_generated ~/ _block) * _block;
    if (keepFrom > _tailStart) {
      _tail.removeRange(0, keepFrom - _tailStart);
      _tailStart = keepFrom;
    }
  }

  /// The read has ended: every piece has been given.
  void end() => _ended = true;

  /// Moves playback to stream sample [target], clamped to [0, limit]. Takes
  /// the output from the read on the first move. Null if the move did not
  /// happen; playback then carries on from where it was, unless the output
  /// failed.
  LiveMove? move(int target) {
    if (_stopped) return null;
    final first = _producer == null;
    if (first) {
      final producer = output.takeProducer();
      if (producer < 0) return null;
      _producer = producer;
      // Until now the read pushed the stream from its start, in order.
      _at = output.pushed();
    }
    var played = output.flush();
    if (played < 0) {
      // A failed flush: on Android the output has failed. On desktop the
      // state says which half failed: still playing (1) means nothing was
      // dropped, so the queued audio plays on and this feeder continues after
      // it; paused (2) means it was dropped but the output did not restart,
      // so everything pushed has played and the move can go ahead.
      final state = output.state();
      if (state == 2) {
        played = output.pushed();
      } else if (state == 1) {
        return null;
      } else {
        _stopped = true;
        return null;
      }
    }
    _at = target.clamp(0, limit);
    _padded = false;
    return _base = LiveMove(_at, played);
  }

  /// Whether the read can end: generation ended, everything is pushed, and
  /// the output has played it all (or stopped).
  /// A paused output never finishes the read: the listener may still move
  /// back before resuming.
  bool get finished =>
      (_stopped || (_ended && (!active || _at >= _generated))) &&
      output.drained() &&
      output.state() != 2;

  /// The stream sample the listener hears now: from the last move, or from
  /// the start while the read still pushes its own audio, in order; null if
  /// unknown. It uses the position the read last checked, so asking cannot
  /// end the read. The silence padding the end after a move is not part of
  /// the read, so the answer stops at the last sample made.
  int? hearing() {
    final played = output.lastProgress();
    if (played < 0) return null;
    final at = listening(played) ?? played;
    return math.min(at, _generated);
  }

  /// The stream sample the listener reaches at [outputFrames], once moved.
  int? listening(int outputFrames) {
    final base = _base;
    if (base == null) return null;
    return base.sample + math.max(0, outputFrames - base.outputFrames);
  }

  /// Whether the output may only be waiting to start (#1397 AC10): after a
  /// move, everything made so far is pushed and less than the output's start
  /// threshold is queued. An output that has not started then plays nothing
  /// until the next piece, which is not a stall. [unknown] stands in for a
  /// threshold the output cannot report.
  bool waitingToStart({required int unknown}) {
    if (!active || _at < _generated) return false;
    var start = output.startFrames();
    if (start < 0) start = unknown;
    return output.pushed() - output.progress() < start;
  }

  // Once the read has ended and everything is pushed, an output holding
  // less than its start threshold, and not started since the move, would
  // never start: silence pads it up to the threshold, so the last moments
  // play (#1397 AC9). Returns null once
  // padded or when no pad is needed.
  FeedState? _padEnd(int producer) {
    if (_padded) return null;
    final start = output.startFrames();
    final played = output.progress();
    final queued = output.pushed() - played;
    final base = _base;
    // A track that has played since the move has started: no pad.
    final started = base != null && played > base.outputFrames;
    if (start <= 0 || started || queued < 0 || queued >= start) {
      _padded = true;
      return null;
    }
    // In pieces the output accepts: it refuses more than [maxChunk] at once.
    final result = output.pushAs(
      producer,
      Float32List(math.min(maxChunk, start - queued)),
    );
    if (result > 0) return _padEnd(producer);
    if (result == 0) return FeedState.full;
    if (result == -2) return FeedState.paused;
    _stopped = true;
    return FeedState.done;
  }

  /// Pushes what is ready until the output is full, paused or caught up.
  FeedState pump() {
    final producer = _producer;
    if (producer == null) return FeedState.idle;
    while (true) {
      if (_stopped) return FeedState.done;
      if (_at >= _generated) {
        if (!_ended) return FeedState.waiting;
        return _padEnd(producer) ?? FeedState.done;
      }
      final Int16List samples;
      if (_at >= _tailStart) {
        final from = _at - _tailStart;
        final count = math.min(maxChunk, _tail.length - from);
        samples = Int16List.fromList(_tail.sublist(from, from + count));
      } else {
        // Everything before the tail is in whole frames on file.
        samples = file.read(_at, math.min(maxChunk, _tailStart - _at));
        if (samples.isEmpty) return FeedState.waiting;
      }
      final floats = Float32List(samples.length);
      for (var i = 0; i < samples.length; i++) {
        floats[i] = samples[i] / 32767;
      }
      final result = output.pushAs(producer, floats);
      if (result > 0) {
        _at += math.min(result, samples.length);
      } else if (result == 0) {
        return FeedState.full;
      } else if (result == -2) {
        return FeedState.paused;
      } else {
        _stopped = true;
        return FeedState.done;
      }
    }
  }

  void close() => file.close();
}

/// The worker's side of a feeder isolate.
class LiveFeederClient {
  LiveFeederClient._(this._isolate, this.commands, this._events, this._replies);

  final Isolate _isolate;

  /// Where moves go: `{'move': sample, 'reply': SendPort}`. The reply is
  /// `{'sample': s, 'outputFrames': f}`, or `{'refused': true}`.
  final SendPort commands;
  final ReceivePort _events;
  final StreamIterator<Object?> _replies;
  bool _ended = false;
  FeederEnd? _end;

  // The feeder's one terminal reply (an end, a failure, a close, or its exit),
  // read once and shared by every wait, so a wait that timed out never leaves
  // a second read of the stream pending.
  Future<FeederEnd>? _terminal;
  Future<FeederEnd> get _next => _terminal ??= _nextEnd();

  /// Starts a feeder for the read whose output is session [audio] and whose
  /// staging file is [path]. [attach] opens the output inside the feeder.
  static Future<LiveFeederClient> spawn({
    required int audio,
    required String path,
    ReadPlayback Function(int)? attach,
    Duration? stallAfter,
  }) async {
    final events = ReceivePort();
    final replies = StreamIterator<Object?>(events);
    // An exit or an uncaught error arrives as a message that is not a Map,
    // so a feeder that dies never holds the read's end.
    final isolate = await Isolate.spawn(
      liveFeederEntry,
      <String, Object?>{
        'audio': audio,
        'path': path,
        'events': events.sendPort,
        'attach': ?attach,
        'stallMs': ?stallAfter?.inMilliseconds,
      },
      onExit: events.sendPort,
      onError: events.sendPort,
    );
    if (!await replies.moveNext() || replies.current is! SendPort) {
      isolate.kill(priority: Isolate.immediate);
      events.close();
      throw StateError('Feeder did not start.');
    }
    return LiveFeederClient._(
      isolate,
      replies.current as SendPort,
      events,
      replies,
    );
  }

  /// A piece the read generated, after it was written to the file.
  void piece(Float32List samples) => commands.send({
    'piece': TransferableTypedData.fromList([samples]),
  });

  /// The read has ended. Moves stay possible until the output has played
  /// everything (or stopped); then the feeder stops, and this says whether a
  /// move took the output, and whether playback then stalled or the feeder
  /// failed. A feeder that exited, or failed before any move, ends the wait
  /// at once with `taken` false: the read's own drain follows.
  Future<FeederEnd> end() async {
    if (_end case final FeederEnd ended) return ended;
    commands.send({'end': true});
    _ended = true;
    return _end = await _next;
  }

  /// After the output stopped while a move held it: the feeder's failure,
  /// if that is why it stopped, or null for a Stop. A feeder that fails
  /// after a move stops the output, which is how the read, busy generating,
  /// learns of it; the reason arrives here once generation unwinds (#1397).
  Future<String?> failureAfterMove({
    Duration wait = const Duration(milliseconds: 500),
  }) async {
    if (_end case final FeederEnd ended) return ended.failure;
    final FeederEnd ended;
    try {
      ended = await _next.timeout(wait);
    } on TimeoutException {
      return null;
    }
    _ended = true;
    _end = ended;
    return ended.failure;
  }

  Future<FeederEnd> _nextEnd() async {
    const gone = (taken: false, stalled: false, failure: null);
    if (!await _replies.moveNext()) return gone;
    final reply = _replies.current;
    if (reply is! Map) return gone;
    final taken = reply['taken'] == true;
    final failure = reply['failed'] as String?;
    // A failure before any move leaves the read's own output playing.
    if (failure != null && !taken) return gone;
    return (taken: taken, stalled: reply['stalled'] == true, failure: failure);
  }

  /// Stops the feeder, which closes its handle on the file.
  Future<void> close() async {
    if (_ended) {
      // The feeder finished at end(); its isolate is exiting.
      _isolate.kill(priority: Isolate.immediate);
      _events.close();
      return;
    }
    commands.send({'close': true});
    try {
      // The feeder closes its handle on the file before it answers.
      await _next.timeout(const Duration(seconds: 2));
    } catch (_) {
      // Killed below either way.
    }
    _isolate.kill(priority: Isolate.immediate);
    _events.close();
  }
}

/// The feeder isolate: see [LiveFeederClient].
@pragma('vm:entry-point')
void liveFeederEntry(Map<String, Object?> start) {
  final events = start['events'] as SendPort;
  final LiveReadFeeder feeder;
  try {
    final attach =
        start['attach'] as ReadPlayback Function(int)? ??
        PlaybackSession.attach;
    final output = liveFeedOutput(attach(start['audio'] as int));
    if (output == null) throw StateError('This output cannot be moved.');
    feeder = LiveReadFeeder(
      output,
      LiveFeedFile.flac(File(start['path'] as String)),
    );
  } catch (error) {
    events.send({'failed': '$error'});
    return;
  }
  final commands = ReceivePort();
  Timer? retry;
  var ending = false, closed = false;
  final watch = start['stallMs'] is int
      ? EndWatch(limit: Duration(milliseconds: start['stallMs'] as int))
      : EndWatch();
  final clock = Stopwatch()..start();
  // How often the stall watch asks for the played position while the read
  // is being made; a short test limit is checked more often.
  final stallCheckEvery = watch.limit < const Duration(seconds: 3)
      ? watch.limit ~/ 3
      : const Duration(seconds: 1);
  var nextStallCheck = Duration.zero;
  // The start threshold assumed for an output that cannot report its own
  // (milliseconds).
  const unknownStartMs = 1000;

  void finish(Map<String, Object?> reply) {
    // Moves stay possible until here, so the worker's drain sees no flush.
    if (closed) return;
    closed = true;
    retry?.cancel();
    feeder.close();
    events.send(reply);
    commands.close();
  }

  // After a move the read's audio plays only through this feeder, so a
  // failure stops the output: the read sees it stopped at its next piece,
  // instead of generating the rest in silence. The reason is sent first.
  void fail(Object error) {
    final taken = feeder.active;
    finish({'failed': '$error', 'taken': taken});
    if (taken) {
      try {
        feeder.output.stop();
      } catch (_) {
        // The output is already gone.
      }
    }
  }

  void pump() {
    retry?.cancel();
    retry = null;
    if (closed) return;
    final FeedState state;
    try {
      state = feeder.pump();
    } catch (error) {
      fail(error);
      return;
    }
    if (ending) {
      // The feeder owns the end of the read: moves stay possible until the
      // output has played everything, so a drain after it sees no flush.
      final bool drained;
      try {
        drained = feeder.finished;
      } catch (error) {
        fail(error);
        return;
      }
      if (drained) {
        finish({'taken': feeder.active});
        return;
      }
      try {
        if (watch.stalled(
          feeder.output.state(),
          feeder.output.progress(),
          clock.elapsed,
        )) {
          finish({'taken': feeder.active, 'stalled': true});
          return;
        }
      } catch (error) {
        fail(error);
        return;
      }
      retry = Timer(const Duration(milliseconds: 30), pump);
      return;
    }
    // After a move, while the read is still being made, an output that
    // plays nothing for the limit is stalled (#1397): the read is told at
    // once, rather than when generation ends. Waiting for audio is not a
    // stall: an output with nothing left to play, or one that may still be
    // waiting to start ([LiveReadFeeder.waitingToStart]). After a flush an
    // Android track does not start until its start threshold is queued, so
    // a move to the newest audio may play nothing until the next piece.
    // Checked about once a second, not on every pump: asking for the played
    // position just as the route changes can throw.
    if (feeder.active) {
      if (clock.elapsed < nextStallCheck) {
        retry = Timer(const Duration(milliseconds: 30), pump);
        return;
      }
      nextStallCheck = clock.elapsed + stallCheckEvery;
      try {
        final output = feeder.output;
        final rate = feeder.file.rate > 0 ? feeder.file.rate : 24000;
        if (output.drained() ||
            feeder.waitingToStart(unknown: rate * unknownStartMs ~/ 1000)) {
          watch.reset();
        } else if (watch.stalled(
          output.state(),
          output.progress(),
          clock.elapsed,
        )) {
          fail(StateError('Audio output stalled.'));
          return;
        }
      } catch (error) {
        fail(error);
        return;
      }
      retry = Timer(const Duration(milliseconds: 30), pump);
      return;
    }
    if (state == FeedState.full || state == FeedState.paused) {
      retry = Timer(const Duration(milliseconds: 30), pump);
    }
  }

  commands.listen((message) {
    if (closed || message is! Map) return;
    if (message['piece'] case final TransferableTypedData data) {
      feeder.piece(data.materialize().asFloat32List());
      pump();
    } else if (message['move'] case final int target) {
      final reply = message['reply'] as SendPort?;
      LiveMove? moved;
      try {
        moved = feeder.move(target);
      } catch (_) {
        moved = null;
      }
      reply?.send(
        moved == null
            ? {'refused': true}
            : {
                'sample': moved.sample,
                'outputFrames': moved.outputFrames,
                'ended': feeder.ended,
                'generated': feeder.generated,
              },
      );
      pump();
    } else if (message['where'] case final SendPort reply) {
      // Where playback is, for the live read's controls (#1397).
      try {
        final sample = feeder.hearing();
        if (sample == null) throw StateError('position unknown');
        reply.send({
          'sample': sample,
          'limit': feeder.limit,
          'ended': feeder.ended,
          'rate': feeder.file.rate,
        });
      } catch (_) {
        reply.send({'refused': true});
      }
    } else if (message['end'] == true) {
      ending = true;
      feeder.end();
      pump();
    } else if (message['close'] == true) {
      finish({'closed': true});
    }
  });
  events.send(commands.sendPort);
}
