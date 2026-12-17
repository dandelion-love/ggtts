import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import 'playback_timeline.dart';

/// One piece of a read on the chart's time axis, in ms since the stream began.
/// Times come from the callback timings ([DeliveryTiming]), so playback is
/// estimated from delivery, not measured at the device.
class ReadChartPiece {
  const ReadChartPiece({
    required this.arrivalMs,
    required this.audioMs,
    required this.holdMs,
    required this.waitMs,
    required this.playStartMs,
  });

  /// When the piece was handed to the output: the sum of the waits so far.
  final int arrivalMs;
  final int audioMs;

  /// A planned pause before the piece (a hold at punctuation), not a stall.
  final int holdMs;

  /// Unplanned silence before the piece: playback had run out of audio.
  final int waitMs;
  final int playStartMs;
  int get playEndMs => playStartMs + audioMs;
}

/// The read as the chart draws it: when each piece arrived, and when it would
/// play if playback starts with the first piece and plays every later piece as
/// soon as it has arrived and the previous one (and any planned hold) is over.
class ReadChartModel {
  ReadChartModel._(this.pieces);

  factory ReadChartModel.of(List<DeliveryTiming> deliveries) {
    final pieces = <ReadChartPiece>[];
    var arrival = 0, end = 0;
    for (var i = 0; i < deliveries.length; i++) {
      final d = deliveries[i];
      arrival += d.waitMs;
      final separateHold = i == 0 ? 0 : d.holdMs;
      final embeddedHold = i == 0
          ? 0
          : (deliveries[i - 1].embeddedHoldAfterMs ?? 0).clamp(
              0,
              deliveries[i - 1].audioMs,
            );
      final hold = separateHold + embeddedHold;
      // Embedded hold is already in the preceding piece's audio duration.
      final planned = i == 0 ? arrival : end + separateHold;
      final start = math.max(arrival, planned);
      pieces.add(
        ReadChartPiece(
          arrivalMs: arrival,
          audioMs: d.audioMs,
          holdMs: hold,
          waitMs: i == 0 ? 0 : math.max(0, arrival - planned),
          playStartMs: start,
        ),
      );
      end = start + d.audioMs;
    }
    return ReadChartModel._(List.unmodifiable(pieces));
  }

  final List<ReadChartPiece> pieces;

  int get lastArrivalMs => pieces.isEmpty ? 0 : pieces.last.arrivalMs;
  int get playEndMs => pieces.isEmpty ? 0 : pieces.last.playEndMs;
  int get audioMs => pieces.fold(0, (a, p) => a + p.audioMs);
  int get firstAudioMs => pieces.isEmpty ? 0 : pieces.first.arrivalMs;

  /// Unplanned silence after first audio, every gap counted.
  int get waitMs => pieces.fold(0, (a, p) => a + p.waitMs);
  int get holdMs => pieces.fold(0, (a, p) => a + p.holdMs);

  /// Audio generated (handed over) by [t].
  int generatedAt(int t) =>
      pieces.where((p) => p.arrivalMs <= t).fold(0, (a, p) => a + p.audioMs);

  /// Audio played by [t], on the estimate above.
  int playedAt(int t) => pieces.fold(
    0,
    (a, p) => a + (t - p.playStartMs).clamp(0, p.audioMs).toInt(),
  );

  /// Pieces handed over by [t].
  int arrivedAt(int t) => pieces.where((p) => p.arrivalMs <= t).length;
}

/// What the chart reads each frame. The chart polls it, so a full-screen copy
/// keeps up with a read the page is still receiving.
class ReadChartSnapshot {
  const ReadChartSnapshot({
    required this.deliveries,
    this.live = false,
    this.partial = false,
    this.expectedPieces,
    this.expectedEndMs,
    this.streamElapsedMs,
  });
  final List<DeliveryTiming> deliveries;

  /// The read is running: the clock moves.
  final bool live;

  /// The read is running or stopped before its end.
  final bool partial;

  /// The planned piece count, when the scheduler gives one.
  final int? expectedPieces;

  /// Time since the render worker entered this stream. Excludes model load.
  final int? streamElapsedMs;

  /// The predicted end of generation in ms since the stream began, when the
  /// scheduler gives one.
  final int? expectedEndMs;
}

/// One chart for a read, replacing the progress bar and the piece list: time
/// since the stream began across, seconds of audio up. The light band is the
/// audio generated so far, the solid band the audio played, so the gap between
/// them is the audio ready ahead of the playhead. Orange marks unplanned waits
/// (playback ran dry), the tertiary colour planned holds. Every piece is a tick
/// on the generated band, and the chart scales to fit the whole read. Between
/// pieces, the playhead and the generation front move with the clock; tap to
/// open it full screen.
class ReadChart extends StatefulWidget {
  const ReadChart({
    super.key,
    required this.snapshot,
    this.height = 28,
    this.fullScreen = false,
    this.clockMs,
  });

  final ReadChartSnapshot Function() snapshot;
  final double height;
  final bool fullScreen;

  /// A monotonic clock in ms, for tests; a stopwatch by default.
  final int Function()? clockMs;

  @override
  State<ReadChart> createState() => _ReadChartState();
}

class _ReadChartState extends State<ReadChart>
    with SingleTickerProviderStateMixin {
  late final Ticker _ticker;
  final _watch = Stopwatch()..start();
  // The chart's clock: model time at the anchor, plus clock time since it.
  int _anchorModelMs = 0;
  int _anchorClockMs = 0;
  int _pieces = -1;
  int _nowMs = 0;
  int _lastPaintClockMs = -1000;
  late ReadChartSnapshot _snap;
  late ReadChartModel _model;

  int _clock() => widget.clockMs?.call() ?? _watch.elapsedMilliseconds;

  @override
  void initState() {
    super.initState();
    _snap = widget.snapshot();
    _model = ReadChartModel.of(_snap.deliveries);
    _anchorClockMs = _clock();
    _ticker = createTicker((_) => _tick());
    _refresh(force: true);
  }

  @override
  void didUpdateWidget(ReadChart old) {
    super.didUpdateWidget(old);
    _refresh(force: true);
  }

  @override
  void dispose() {
    _ticker.dispose();
    super.dispose();
  }

  void _tick() {
    // About 30 frames a second is smooth and leaves the CPU to the engine.
    final now = _clock();
    if (now - _lastPaintClockMs < 30 && _snap.deliveries.length == _pieces) {
      return;
    }
    setState(() => _refresh());
  }

  void _refresh({bool force = false}) {
    _snap = widget.snapshot();
    final clock = _clock();
    _lastPaintClockMs = clock;
    final count = _snap.deliveries.length;
    if (count != _pieces || force) {
      if (count != _pieces) {
        _model = ReadChartModel.of(_snap.deliveries);
        // Re-anchor on the newest piece, never moving the clock back: waits
        // leave out callback time, so model time runs slightly slow.
        final current = _anchorModelMs + clock - _anchorClockMs;
        // The first piece anchors the clock at its arrival, also when the
        // chart was built empty: the time before it includes the model load,
        // which the waits do not.
        _anchorModelMs = _pieces <= 0
            ? _model.lastArrivalMs
            : math.max(_model.lastArrivalMs, current);
        _anchorClockMs = clock;
        _pieces = count;
      }
    }
    if (_snap.live) {
      // This chart can mount before a cold load. Use the same stream origin
      // as the prediction until the first actual delivery anchors the plot.
      if (count == 0 && _snap.streamElapsedMs != null) {
        _anchorModelMs = _snap.streamElapsedMs!;
        _anchorClockMs = clock;
      }
      _nowMs = _anchorModelMs + clock - _anchorClockMs;
      if (!_ticker.isActive) _ticker.start();
    } else {
      if (_ticker.isActive) _ticker.stop();
      // A finished read shows its whole course; a stopped one where it stopped.
      _nowMs = _snap.partial
          ? math.max(_nowMs, _model.lastArrivalMs)
          : math.max(_nowMs, math.max(_model.lastArrivalMs, _model.playEndMs));
      _anchorModelMs = _nowMs;
      _anchorClockMs = clock;
    }
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final colors = ReadChartColors.of(scheme);
    final m = _model;
    final now = _nowMs;
    final generated = m.generatedAt(now);
    final played = m.playedAt(now);
    final status = readChartStatus(m, now, _snap);
    final chart = Semantics(
      label: 'Read chart. $status',
      button: !widget.fullScreen,
      child: ExcludeSemantics(
        child: CustomPaint(
          key: const Key('read_chart_canvas'),
          size: Size(double.infinity, widget.height),
          painter: ReadChartPainter(
            model: m,
            nowMs: now,
            generatedMs: generated,
            playedMs: played,
            expectedEndMs: _snap.expectedEndMs,
            colors: colors,
          ),
        ),
      ),
    );
    return Column(
      key: Key(widget.fullScreen ? 'read_chart_full' : 'read_chart'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: widget.fullScreen ? MainAxisSize.max : MainAxisSize.min,
      children: [
        if (widget.fullScreen)
          Expanded(child: chart)
        else
          InkWell(
            key: const Key('read_chart_open'),
            onTap: () => Navigator.of(context).push(
              MaterialPageRoute<void>(
                fullscreenDialog: true,
                builder: (_) => ReadChartPage(
                  snapshot: widget.snapshot,
                  clockMs: widget.clockMs,
                ),
              ),
            ),
            child: chart,
          ),
        const SizedBox(height: 4),
        Text(
          status,
          key: const Key('read_chart_status'),
          style: Theme.of(context).textTheme.bodySmall,
        ),
        if (widget.fullScreen) ...[
          const SizedBox(height: 4),
          ReadChartLegend(colors: colors),
        ],
      ],
    );
  }
}

String _s(int ms) => '${(ms / 1000).toStringAsFixed(1)} s';

/// The chart's one-line reading: pieces, audio played and ready, waits and
/// holds, and the expected end when the scheduler predicts one.
String readChartStatus(ReadChartModel m, int now, ReadChartSnapshot snap) {
  if (m.pieces.isEmpty) {
    if (!snap.live) return 'No audio yet';
    return [
      if (snap.expectedPieces != null) 'Piece 0 of ${snap.expectedPieces}',
      'Waiting for first audio · ${_s(now)}',
      if (snap.expectedEndMs != null && snap.expectedEndMs! > now)
        'about ${_s(snap.expectedEndMs! - now)} left to generate',
    ].join(' · ');
  }
  final arrived = m.arrivedAt(now);
  final played = m.playedAt(now);
  final ahead = m.generatedAt(now) - played;
  final total = snap.expectedPieces;
  final parts = <String>[
    total != null && total >= arrived
        ? 'Piece $arrived of $total'
        : '$arrived ${arrived == 1 ? 'piece' : 'pieces'}',
    if (snap.live && snap.expectedEndMs != null && snap.expectedEndMs! > now)
      'about ${_s(snap.expectedEndMs! - now)} left to generate',
    '${_s(played)} of ${_s(m.generatedAt(now))} played',
    if (snap.live && ahead > 0) '${_s(ahead)} ready ahead',
    if (m.waitMs > 0) '${_s(m.waitMs)} waiting',
    if (m.holdMs > 0) '${_s(m.holdMs)} planned pauses',
  ];
  return parts.join(' · ');
}

class ReadChartColors {
  const ReadChartColors({
    required this.generated,
    required this.played,
    required this.wait,
    required this.hold,
    required this.tick,
    required this.axis,
  });

  factory ReadChartColors.of(ColorScheme s) => ReadChartColors(
    generated: s.primary.withValues(alpha: 0.28),
    played: s.primary,
    wait: Colors.orange,
    hold: s.tertiary,
    tick: s.onSurfaceVariant,
    axis: s.outlineVariant,
  );

  final Color generated, played, wait, hold, tick, axis;
}

class ReadChartLegend extends StatelessWidget {
  const ReadChartLegend({super.key, required this.colors});
  final ReadChartColors colors;

  @override
  Widget build(BuildContext context) {
    Widget item(Color c, String label) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(width: 12, height: 12, color: c),
        const SizedBox(width: 4),
        Text(label, style: Theme.of(context).textTheme.bodySmall),
      ],
    );
    return Wrap(
      spacing: 12,
      runSpacing: 4,
      children: [
        item(colors.generated, 'Generated'),
        item(colors.played, 'Played (estimated)'),
        item(colors.wait, 'Waiting for audio'),
        item(colors.hold, 'Planned pause'),
      ],
    );
  }
}

class ReadChartPainter extends CustomPainter {
  ReadChartPainter({
    required this.model,
    required this.nowMs,
    required this.generatedMs,
    required this.playedMs,
    required this.colors,
    this.expectedEndMs,
  });

  final ReadChartModel model;
  final int nowMs, generatedMs, playedMs;
  final int? expectedEndMs;
  final ReadChartColors colors;

  @override
  void paint(Canvas canvas, Size size) {
    final m = model;
    final xMax = math
        .max(
          1000,
          [
            nowMs,
            m.playEndMs,
            m.lastArrivalMs,
            expectedEndMs ?? 0,
          ].reduce(math.max),
        )
        .toDouble();
    final yMax = math.max(1000, m.audioMs).toDouble();
    double x(int t) => size.width * t / xMax;
    double y(int a) => size.height - size.height * a / yMax;
    final axis = Paint()
      ..color = colors.axis
      ..strokeWidth = 1;
    canvas.drawLine(
      Offset(0, size.height - .5),
      Offset(size.width, size.height - .5),
      axis,
    );
    // Generated: a step up at each arrival, extended to now.
    final gen = Path()..moveTo(0, size.height);
    var level = 0;
    for (final p in m.pieces) {
      if (p.arrivalMs > nowMs) break;
      gen.lineTo(x(p.arrivalMs), y(level));
      level += p.audioMs;
      gen.lineTo(x(p.arrivalMs), y(level));
    }
    gen
      ..lineTo(x(nowMs), y(level))
      ..lineTo(x(nowMs), size.height)
      ..close();
    canvas.drawPath(gen, Paint()..color = colors.generated);
    // Played: rises while a piece plays, flat through waits and holds.
    final play = Path()..moveTo(0, size.height);
    var done = 0;
    for (final p in m.pieces) {
      if (p.playStartMs >= nowMs) break;
      play.lineTo(x(p.playStartMs), y(done));
      final end = math.min(nowMs, p.playEndMs);
      done += end - p.playStartMs;
      play.lineTo(x(end), y(done));
    }
    play
      ..lineTo(x(nowMs), y(done))
      ..lineTo(x(nowMs), size.height)
      ..close();
    canvas.drawPath(play, Paint()..color = colors.played);
    // Waits and holds, over the bands across the full height, up to now. A
    // band is at least 2 px wide, so a short pause still shows on a long read.
    for (final p in m.pieces) {
      if (p.holdMs > 0) {
        final a = p.playStartMs - p.waitMs - p.holdMs;
        final b = math.min(nowMs, a + p.holdMs);
        if (b > a) {
          canvas.drawRect(
            Rect.fromLTRB(x(a), 0, math.max(x(b), x(a) + 2), size.height),
            Paint()..color = colors.hold.withValues(alpha: 0.55),
          );
          // A planned pause is marked at the top, a stall is not.
          canvas.drawRect(
            Rect.fromLTRB(x(a), 0, math.max(x(b), x(a) + 2), 3),
            Paint()..color = colors.hold,
          );
        }
      }
      if (p.waitMs > 0) {
        final a = p.playStartMs - p.waitMs;
        final b = math.min(nowMs, p.playStartMs);
        if (b > a) {
          canvas.drawRect(
            Rect.fromLTRB(x(a), 0, math.max(x(b), x(a) + 2), size.height),
            Paint()..color = colors.wait.withValues(alpha: 0.55),
          );
        }
      }
    }
    // Every piece, a tick at its arrival on the generated edge.
    final tick = Paint()
      ..color = colors.tick
      ..strokeWidth = 1;
    level = 0;
    for (final p in m.pieces) {
      if (p.arrivalMs > nowMs) break;
      level += p.audioMs;
      canvas.drawLine(
        Offset(x(p.arrivalMs), y(level)),
        Offset(x(p.arrivalMs), y(level) + 4),
        tick,
      );
    }
    // The playhead and the generation front at now.
    canvas.drawLine(
      Offset(x(nowMs), 0),
      Offset(x(nowMs), size.height),
      Paint()
        ..color = colors.played
        ..strokeWidth = 1.5,
    );
    canvas.drawCircle(
      Offset(x(nowMs), y(playedMs)),
      3,
      Paint()..color = colors.played,
    );
    if (expectedEndMs != null && expectedEndMs! > nowMs) {
      canvas.drawLine(
        Offset(x(expectedEndMs!), 0),
        Offset(x(expectedEndMs!), size.height),
        axis,
      );
    }
  }

  @override
  bool shouldRepaint(ReadChartPainter old) =>
      old.nowMs != nowMs ||
      old.model != model ||
      old.colors.generated != colors.generated ||
      old.colors.played != colors.played ||
      old.colors.wait != colors.wait ||
      old.colors.hold != colors.hold ||
      old.colors.tick != colors.tick ||
      old.colors.axis != colors.axis ||
      old.expectedEndMs != expectedEndMs;
}

/// The chart full screen, with every piece listed below it.
class ReadChartPage extends StatefulWidget {
  const ReadChartPage({super.key, required this.snapshot, this.clockMs});
  final ReadChartSnapshot Function() snapshot;
  final int Function()? clockMs;

  @override
  State<ReadChartPage> createState() => _ReadChartPageState();
}

class _ReadChartPageState extends State<ReadChartPage> {
  Timer? _poll;

  @override
  void initState() {
    super.initState();
    // The piece list follows a read still running.
    _poll = Timer.periodic(const Duration(milliseconds: 500), (_) {
      if (mounted && widget.snapshot().live) setState(() {});
    });
  }

  @override
  void dispose() {
    _poll?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final model = ReadChartModel.of(widget.snapshot().deliveries);
    return Scaffold(
      appBar: AppBar(title: const Text('Read chart')),
      body: SafeArea(
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                flex: 3,
                child: ReadChart(
                  snapshot: widget.snapshot,
                  fullScreen: true,
                  clockMs: widget.clockMs,
                  height: double.infinity,
                ),
              ),
              const Divider(),
              Expanded(
                flex: 2,
                child: ListView.builder(
                  key: const Key('read_chart_pieces'),
                  itemCount: model.pieces.length,
                  itemBuilder: (context, i) {
                    final p = model.pieces[i];
                    return Text(
                      '${i + 1}: arrived ${_s(p.arrivalMs)} · '
                      '${_s(p.audioMs)} audio'
                      '${p.holdMs > 0 ? ' · ${_s(p.holdMs)} planned pause' : ''}'
                      '${p.waitMs > 0 ? ' · ${_s(p.waitMs)} waiting' : ''}',
                      style: Theme.of(context).textTheme.bodySmall,
                    );
                  },
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
