import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import 'read_timing.dart';
import 'piece_explanation.dart';

int readTimingMaxTimelineMs(List<ReadTimingPiece> pieces) {
  var maximum = 1;
  for (var i = 0; i < pieces.length; i++) {
    final piece = pieces[i];
    maximum = math.max(maximum, piece.plannedArrival.offsetMs ?? 0);
    maximum = math.max(maximum, piece.estimatedArrivalMs ?? 0);
    maximum = math.max(maximum, piece.deadlineMs ?? 0);
    final outputStart = readTimingOutputStartMs(piece, index: i);
    if (outputStart != null && piece.deliveredAudioMs != null) {
      maximum = math.max(maximum, outputStart + piece.deliveredAudioMs!);
    }
  }
  return maximum;
}

int? readTimingOutputStartMs(ReadTimingPiece piece, {required int index}) {
  final arrival = piece.estimatedArrivalMs;
  if (arrival == null) return null;
  if (index == 0) return arrival;
  final deadline = piece.deadlineMs;
  if (deadline == null) return null;
  return math.max(arrival, deadline);
}

/// The opt-in, text-local diagnostic view. It displays estimates and measured
/// engine events from the same snapshot the replay tool serializes.
class PlaybackTimingPanel extends StatefulWidget {
  const PlaybackTimingPanel({
    super.key,
    required this.snapshot,
    required this.inputText,
    required this.language,
    required this.voice,
    required this.decoder,
    required this.audioAvailable,
    this.provisional = false,
    this.sourceLabel = 'Reader input · source metadata unavailable',
    this.clipType = 'Reader input',
    this.fixtureId,
    this.attempt,
    this.model = 'Unknown',
    this.benchmarkVerdict = 'Not recorded',
  });

  final ReadTimingSnapshot snapshot;
  final String inputText;
  final String language;
  final String voice;
  final String decoder;
  final bool audioAvailable;
  final bool provisional;
  final String sourceLabel;
  final String clipType;
  final String? fixtureId, attempt;
  final String model, benchmarkVerdict;

  @override
  State<PlaybackTimingPanel> createState() => _PlaybackTimingPanelState();
}

class _PlaybackTimingPanelState extends State<PlaybackTimingPanel> {
  int _selected = 0;

  String _ms(int? value) => value == null ? 'Unknown' : '$value ms';

  @override
  Widget build(BuildContext context) {
    final s = widget.snapshot;
    final appTiming = s.clockOrigin == readTimingAppClockOrigin;
    final pieces = s.pieces;
    final chartScale = math.max(
      1.0,
      MediaQuery.textScalerOf(context).scale(12) / 12,
    );
    final selected = pieces.isEmpty
        ? null
        : pieces[_selected.clamp(0, pieces.length - 1)];
    final plannedChars = pieces.fold<int>(0, (n, p) => n + (p.characters ?? 0));
    final inputRunes = widget.inputText.runes.toList(growable: false);
    final wire = s.toJson();
    final spansValid = verifiedPieceCoverage(
      (wire['pieces'] as List).cast<Map>(),
      inputRunes.length,
    );
    final explanation = selected == null
        ? const <String, String>{}
        : explainTimingPiece(
            wire,
            _selected.clamp(0, pieces.length - 1),
            verifiedSpan: spansValid,
          );
    final selectedText = spansValid && selected != null
        ? String.fromCharCodes(
            inputRunes
                .skip(selected.sourceStartChar!)
                .take(selected.sourceEndChar! - selected.sourceStartChar!),
          )
        : null;
    final contextText = selectedText == null || selected == null
        ? null
        : String.fromCharCodes(
            inputRunes
                .skip(math.max(0, selected.sourceStartChar! - 12))
                .take(
                  math.min(inputRunes.length, selected.sourceEndChar! + 12) -
                      math.max(0, selected.sourceStartChar! - 12),
                ),
          );
    final contextPrefixLength = selectedText == null || selected == null
        ? 0
        : selected.sourceStartChar! -
              math.max(0, selected.sourceStartChar! - 12).toInt();
    final contextSuffixStart =
        contextPrefixLength + (selectedText?.runes.length ?? 0);
    final worstPiece = pieces
        .where((p) => p.shortageMs != null)
        .fold<ReadTimingPiece?>(
          null,
          (worst, p) =>
              worst == null || p.shortageMs! > worst.shortageMs! ? p : worst,
        );
    return Card(
      key: Key(
        widget.provisional
            ? 'provisional_playback_timing'
            : 'playback_diagnostics_panel',
      ),
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                widget.provisional
                    ? 'Live provisional timing'
                    : 'Playback diagnostics',
                key: widget.provisional
                    ? const Key('provisional_timing_caption')
                    : null,
                style: Theme.of(context).textTheme.titleMedium,
              ),
              const SizedBox(height: 4),
              Text(
                '${widget.clipType}${widget.fixtureId == null ? '' : ' · ${widget.fixtureId}'} · Actual length ${inputRunes.length} Unicode characters · Planned ${plannedChars == 0 ? 'unknown' : '$plannedChars characters'} · ${pieces.length} pieces',
              ),
              Text('Source ${widget.sourceLabel}'),
              Text(
                'Read ID ${s.readId} · Attempt ${widget.attempt ?? 'unknown'} · Language ${widget.language} · Model ${widget.model}',
              ),
              Text(
                'Voice ${widget.voice} · Decoder ${widget.decoder} · ${widget.audioAvailable ? 'Saved audio available' : 'Saved audio unavailable'}',
              ),
              Text(
                'Read completion ${s.completion} · Benchmark verdict ${widget.benchmarkVerdict}',
              ),
              Text(
                appTiming
                    ? 'Clock origin: app read-tap stopwatch. Arrival marks when the app received each piece-metrics message. The estimated output cursor assumes continuous playback from app receipt; native render timings, device presentation, and audible onset are separate or unknown.'
                    : 'Clock origin: ${s.clockOrigin}. The estimated output cursor assumes immediate continuous playback from callback delivery; device presentation and audible speech onset are unknown.',
              ),
              if (s.appClockMs.isNotEmpty)
                Text(
                  'App clock from read tap: model ready ${_ms(s.appClockMs['model_ready'])} · first software callback ${_ms(s.appClockMs['first_software_callback'])}.${appTiming ? '' : ' Pipeline clock is separate and unaligned.'}',
                ),
              const SizedBox(height: 8),
              Wrap(
                spacing: 16,
                runSpacing: 6,
                children: [
                  _metric(
                    'Estimated first retained sample',
                    _ms(s.estimatedRetainedSampleMs),
                  ),
                  _metric(
                    'Largest estimated queue shortage',
                    worstPiece == null
                        ? 'Unknown'
                        : '${_ms(worstPiece.shortageMs)} · piece ${worstPiece.order + 1}',
                  ),
                  _metric('Generation', _ms(s.generationMs)),
                  _metric('Retained audio', _ms(s.retainedAudioMs)),
                  _metric(
                    'Retained RTF',
                    s.retainedRtf?.toStringAsFixed(3) ?? 'Unknown',
                  ),
                  _metric(
                    'Legacy RTF',
                    s.legacyRtf?.toStringAsFixed(3) ?? 'Unknown',
                  ),
                ],
              ),
              const SizedBox(height: 8),
              if (selected != null) ...[
                Text(
                  'Piece ${selected.order + 1} · ${selected.characters ?? 'Unknown'} characters',
                ),
                Text(
                  'Planned arrival ${selected.plannedArrival.offsetMs == null ? 'Unknown' : _ms(selected.plannedArrival.offsetMs)} · ${appTiming ? 'App received' : 'Actual software callback'} ${_ms(selected.estimatedArrivalMs)} · Estimated output cursor ${_ms(selected.deadlineMs)} · Reserve ${_ms(selected.reserveMs)} · Estimated queue shortage ${_ms(selected.shortageMs)}',
                ),
                Text(
                  'Generate ${_ms(selected.stages['generate']?.durationMs)} · Decode ${_ms(selected.stages['decode']?.durationMs)} · Output duration ${_ms(selected.deliveredAudioMs)}',
                  key: const Key('selected_stage_values'),
                ),
                ExpansionTile(
                  key: const Key('piece_explanation'),
                  title: const Text('Piece timing and output'),
                  subtitle: const Text(
                    'Intervals can overlap. Output uses a separate clock.',
                  ),
                  children: [
                    for (final field in explanation.entries)
                      ListTile(
                        dense: true,
                        title: Text(field.key),
                        subtitle: Text(field.value),
                      ),
                    const ListTile(
                      title: Text(
                        'The playback head cannot confirm what was audible.',
                      ),
                    ),
                  ],
                ),
                if (selectedText != null)
                  Text.rich(
                    TextSpan(
                      children: [
                        const TextSpan(text: 'Context: '),
                        TextSpan(
                          text: String.fromCharCodes(
                            contextText!.runes.take(contextPrefixLength),
                          ),
                        ),
                        TextSpan(
                          text: selectedText,
                          style: const TextStyle(
                            fontWeight: FontWeight.bold,
                            backgroundColor: Color(0x553fb8a7),
                          ),
                        ),
                        TextSpan(
                          text: String.fromCharCodes(
                            contextText.runes.skip(contextSuffixStart),
                          ),
                        ),
                      ],
                    ),
                    key: const Key('selected_planned_text'),
                  )
                else
                  const Text(
                    'Verified source span unavailable for the selected plan.',
                  ),
              ],
              const SizedBox(height: 8),
              Text(
                appTiming
                    ? 'App receive times and delivered durations share the same interval chart and table. Native stage durations are unknown and are not inferred.'
                    : 'Aligned tracks: generation duration, decode duration, reserve or shortage, and estimated output. Duration bars start at zero. Open Piece timing and output for observed intervals.',
              ),
              Text(
                'Timeline axis: 0–${readTimingMaxTimelineMs(pieces)} ms · Duration bars use a separate zero-based scale.',
                key: const Key('read_timing_scales'),
              ),
              SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                child: SizedBox(
                  width: math
                      .max(
                        MediaQuery.sizeOf(context).width - 56,
                        720 * chartScale,
                      )
                      .toDouble(),
                  height:
                      _TimingChartPainter.heightFor(pieces.length) * chartScale,
                  child: GestureDetector(
                    key: const Key('read_timing_chart'),
                    behavior: HitTestBehavior.opaque,
                    onTapDown: (details) {
                      final row =
                          ((details.localPosition.dy / chartScale -
                                      _TimingChartPainter.headerHeight) /
                                  _TimingChartPainter.rowHeight)
                              .floor();
                      if (row >= 0 && row < pieces.length) {
                        setState(() => _selected = row);
                      }
                    },
                    child: CustomPaint(
                      painter: _TimingChartPainter(
                        pieces,
                        _selected,
                        Theme.of(context).colorScheme,
                        chartScale,
                      ),
                    ),
                  ),
                ),
              ),
              SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                child: DataTable(
                  columns: [
                    DataColumn(label: Text('Piece')),
                    DataColumn(label: Text('Planned arrival')),
                    DataColumn(label: Text('Generation')),
                    DataColumn(label: Text('Decode')),
                    DataColumn(
                      label: Text(
                        appTiming ? 'App received' : 'Actual arrival',
                      ),
                    ),
                    DataColumn(label: Text('Estimated output cursor')),
                    DataColumn(label: Text('Estimated reserve (ms)')),
                    DataColumn(label: Text('Estimated shortage (ms)')),
                    DataColumn(label: Text('Output duration (ms)')),
                  ],
                  rows: [
                    for (var i = 0; i < pieces.length; i++)
                      DataRow(
                        selected: i == _selected,
                        onSelectChanged: (_) => setState(() => _selected = i),
                        cells: [
                          DataCell(
                            Text(
                              '${pieces[i].order + 1}',
                              key: Key('timing-piece-${pieces[i].order}'),
                            ),
                          ),
                          DataCell(
                            Text(_ms(pieces[i].plannedArrival.offsetMs)),
                          ),
                          DataCell(
                            Text(_ms(pieces[i].stages['generate']?.durationMs)),
                          ),
                          DataCell(
                            Text(_ms(pieces[i].stages['decode']?.durationMs)),
                          ),
                          DataCell(Text(_ms(pieces[i].estimatedArrivalMs))),
                          DataCell(Text(_ms(pieces[i].deadlineMs))),
                          DataCell(Text(_ms(pieces[i].reserveMs))),
                          DataCell(Text(_ms(pieces[i].shortageMs))),
                          DataCell(Text(_ms(pieces[i].deliveredAudioMs))),
                        ],
                      ),
                  ],
                ),
              ),
              const Text(
                'Values distinguish estimates from observations. Callback delivery does not establish that speech was audible.',
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _metric(String label, String value) => SizedBox(
    width: 150,
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(label, style: Theme.of(context).textTheme.labelSmall),
        Text(value, style: Theme.of(context).textTheme.titleSmall),
      ],
    ),
  );
}

class _TimingChartPainter extends CustomPainter {
  const _TimingChartPainter(
    this.pieces,
    this.selectedIndex,
    this.colors,
    this.scale,
  );
  final ColorScheme colors;
  final double scale;
  final List<ReadTimingPiece> pieces;
  final int selectedIndex;

  static const double headerHeight = 28;
  static const double rowHeight = 82;
  static const double left = 92;
  static double heightFor(int count) =>
      headerHeight + math.max(1, count) * rowHeight;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.save();
    canvas.scale(scale);
    _paintChart(canvas, size / scale);
    canvas.restore();
  }

  void _paintChart(Canvas canvas, Size size) {
    // Leave room for the longest duration and reserve labels at the right edge.
    final axisWidth = math.max(1.0, size.width - left - 144);
    final dark = colors.brightness == Brightness.dark;
    final maxMs = readTimingMaxTimelineMs(pieces).toDouble();
    var maxStageMs = 1.0;
    for (final p in pieces) {
      maxStageMs = [
        maxStageMs,
        (p.stages['generate']?.durationMs ?? 0).toDouble(),
        (p.stages['decode']?.durationMs ?? 0).toDouble(),
      ].reduce(math.max);
    }
    final timeScale = axisWidth / maxMs;
    final stageScale = axisWidth / maxStageMs;
    final line = Paint()..strokeWidth = 2;
    final tickCount = 4;
    _label(canvas, 'Read timeline (ms)', Offset(left, 2), 10);
    _label(canvas, 'Duration bars (ms; zero-based)', Offset(left + 145, 2), 10);
    for (var tick = 0; tick <= tickCount; tick++) {
      final x = left + axisWidth * tick / tickCount;
      line
        ..color = colors.outlineVariant
        ..strokeWidth = 1;
      canvas.drawLine(
        Offset(x, headerHeight + 47),
        Offset(x, size.height),
        line,
      );
      _label(
        canvas,
        '${(maxMs * tick / tickCount).round()}',
        Offset(x + 2, 15),
        9,
      );
    }
    for (var i = 0; i < pieces.length; i++) {
      final p = pieces[i];
      final top = headerHeight + i * rowHeight;
      if (i == selectedIndex) {
        canvas.drawRect(
          Rect.fromLTWH(0, top, size.width, rowHeight),
          Paint()..color = colors.primary.withValues(alpha: 0.12),
        );
      }
      _label(
        canvas,
        'Piece ${p.order + 1}',
        const Offset(6, 0).translate(0, top + 4),
        11,
      );
      final tracks = [
        (
          'Gen',
          p.stages['generate']?.durationMs,
          top + 22,
          dark ? const Color(0xff8fc8ff) : const Color(0xff276fbd),
        ),
        (
          'Decode',
          p.stages['decode']?.durationMs,
          top + 36,
          dark ? const Color(0xffd9b8ff) : const Color(0xff795198),
        ),
      ];
      for (final (name, duration, y, color) in tracks) {
        _label(canvas, name, Offset(6, y - 5), 9);
        if (duration != null && duration > 0) {
          line
            ..color = color
            ..strokeWidth = 7;
          canvas.drawLine(
            Offset(left, y),
            Offset(left + duration * stageScale, y),
            line,
          );
          _label(
            canvas,
            '$duration ms',
            Offset(left + duration * stageScale + 4, y - 5),
            9,
          );
        }
      }
      _label(canvas, 'Queue', Offset(6, top + 50), 9);
      final arrival = p.estimatedArrivalMs;
      final deadline = p.deadlineMs;
      if (arrival != null && deadline != null) {
        final start = left + math.min(arrival, deadline) * timeScale;
        final end = left + math.max(arrival, deadline) * timeScale;
        line
          ..color = p.shortageMs != null && p.shortageMs! > 0
              ? colors.error
              : colors.primary
          ..strokeWidth = 6;
        canvas.drawLine(Offset(start, top + 54), Offset(end, top + 54), line);
        _label(
          canvas,
          p.shortageMs != null && p.shortageMs! > 0
              ? 'shortage ${p.shortageMs} ms'
              : p.reserveMs == null
              ? 'reserve unknown'
              : 'reserve ${p.reserveMs} ms',
          Offset(end + 5, top + 49),
          9,
        );
      }
      _label(canvas, 'Output', Offset(6, top + 68), 9);
      final outputStart = readTimingOutputStartMs(p, index: i);
      if (outputStart != null && p.deliveredAudioMs != null) {
        final start = left + outputStart * timeScale;
        final end = left + (outputStart + p.deliveredAudioMs!) * timeScale;
        line
          ..color = colors.secondary
          ..strokeWidth = 7;
        canvas.drawLine(Offset(start, top + 72), Offset(end, top + 72), line);
      }
      if (p.plannedArrival.offsetMs case final planned?) {
        final x = left + planned * timeScale;
        line
          ..color = dark ? const Color(0xffffda76) : const Color(0xff886700)
          ..strokeWidth = 2;
        canvas.drawLine(Offset(x, top + 16), Offset(x, top + 77), line);
      }
      if (arrival != null) {
        final x = left + arrival * timeScale;
        canvas.drawCircle(
          Offset(x, top + 54),
          4,
          Paint()..color = colors.primary,
        );
      }
    }
  }

  @override
  bool shouldRepaint(covariant _TimingChartPainter old) =>
      old.pieces != pieces ||
      old.selectedIndex != selectedIndex ||
      old.colors != colors ||
      old.scale != scale;

  void _label(Canvas canvas, String text, Offset position, double size) {
    final painter = TextPainter(
      text: TextSpan(
        text: text,
        style: TextStyle(
          color: colors.onSurface,
          fontSize: math.max(size, 11.0),
        ),
      ),
      textDirection: TextDirection.ltr,
      maxLines: 1,
    )..layout(maxWidth: 240);
    painter.paint(canvas, position);
  }
}
