import 'l10n/app_localizations.dart';
import 'app_strings.dart';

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

  // Translate only known presentation labels. Keep the replay schema and
  // source text unchanged across locales.
  String _label(String value) {
    final labels = appStrings(context);
    return switch (value) {
      'Source range (zero-based, end excluded)' =>
        labels.viewFieldSourceRangeZeroBasedEndExcluded,
      'Planned arrival (estimated)' => labels.viewFieldPlannedArrivalEstimated,
      'Estimated deadline' => labels.viewFieldEstimatedDeadline,
      'Estimated shortage' => labels.viewFieldEstimatedShortage,
      'Audio delivered' => labels.viewFieldAudioDelivered,
      'Generation' => labels.viewFieldGeneration,
      'Row complete' => labels.viewFieldRowComplete,
      'Decode' => labels.viewFieldDecode,
      'Ordered wait' => labels.viewFieldOrderedWait,
      'Judge' => labels.viewFieldJudge,
      'Piece ready' => labels.viewFieldPieceReady,
      'Callback' => labels.viewFieldCallback,
      'Punctuation' => labels.viewFieldPunctuation,
      'Extra hold' => labels.viewFieldExtraHold,
      'Since first PCM callback' => labels.viewFieldSinceFirstPcmCallback,
      'Accepted by FIFO' => labels.viewFieldAcceptedByFifo,
      'Written to track' => labels.viewFieldWrittenToTrack,
      'Playback head' => labels.viewFieldPlaybackHead,
      'Pending in FIFO' => labels.viewFieldPendingInFifo,
      'Pending on track' => labels.viewFieldPendingOnTrack,
      'Output queue' => labels.viewFieldOutputQueue,
      'Reader input' => labels.viewFieldReaderInput,
      'Reader input · source metadata unavailable' =>
        labels.viewFieldReaderInputSourceMetadataUnavailable,
      'Not recorded' => labels.viewFieldNotRecorded,
      'Default' => labels.viewFieldDefault,
      'Audio queued' => labels.viewFieldAudioQueued,
      'Empty at observation' => labels.viewFieldEmptyAtObservation,
      'Paused' => labels.viewFieldPaused,
      'Unknown' => labels.viewFieldUnknown,
      'complete' => labels.viewFieldComplete,
      'completed' => labels.viewFieldCompleted,
      'incomplete' => labels.viewFieldIncomplete,
      'stopped' => labels.viewFieldStopped,
      'failed' => labels.viewFieldFailed,
      'Live benchmark' => labels.viewFieldLiveBenchmark,
      _ => value,
    };
  }

  String _ms(int? value) =>
      value == null ? appStrings(context).viewUnknown : '$value ms';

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
            notApplicable: appStrings(context).viewNotApplicable,
            durationLabel: appStrings(context).viewDurationLabel,
            estimateLabel: appStrings(context).viewEstimateLabel,
            frameLabel: appStrings(context).viewFrameLabel,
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
                    ? appStrings(context).viewProvisional
                    : appStrings(context).viewDiagnostics,
                key: widget.provisional
                    ? const Key('provisional_timing_caption')
                    : null,
                style: Theme.of(context).textTheme.titleMedium,
              ),
              const SizedBox(height: 4),
              Text(
                appStrings(context).viewChars(
                  ('${_label(widget.clipType)}${widget.fixtureId == null ? '' : ' · ${widget.fixtureId}'}')
                      .toString(),
                  (inputRunes.length).toString(),
                  (plannedChars == 0
                          ? appStrings(context).viewUnknownLower
                          : appStrings(context)
                                .viewCharsPlanned(plannedChars.toString()))
                      .toString(),
                  (pieces.length).toString(),
                ),
              ),
              Text(
                appStrings(context)
                    .viewSource((_label(widget.sourceLabel)).toString()),
              ),
              Text(
                appStrings(context).viewReadId(
                  (s.readId).toString(),
                  (widget.attempt ?? appStrings(context).viewUnknownLower)
                      .toString(),
                  widget.language == 'Unknown' || widget.language == 'Default'
                      ? _label(widget.language)
                      : widget.language,
                  widget.model == 'Unknown' || widget.model == 'Default'
                      ? _label(widget.model)
                      : widget.model,
                ),
              ),
              Text(
                appStrings(context).viewVoice(
                  widget.voice == 'Unknown' || widget.voice == 'Default'
                      ? _label(widget.voice)
                      : widget.voice,
                  widget.decoder == 'Unknown' || widget.decoder == 'Default'
                      ? _label(widget.decoder)
                      : widget.decoder,
                  (widget.audioAvailable
                          ? appStrings(context).viewHasAudio
                          : appStrings(context).viewNoAudio)
                      .toString(),
                ),
              ),
              Text(
                appStrings(context).viewCompletion(
                  (_label(s.completion)).toString(),
                  (_label(widget.benchmarkVerdict)).toString(),
                ),
              ),
              Text(
                appTiming
                    ? appStrings(context).viewProvisionalClock
                    : appStrings(context)
                          .viewOrigin((s.clockOrigin).toString()),
              ),
              if (s.appClockMs.isNotEmpty)
                Text(
                  appStrings(context).viewAppClock(
                    (_ms(s.appClockMs['model_ready'])).toString(),
                    (_ms(s.appClockMs['first_software_callback'])).toString(),
                    (appTiming ? '' : appStrings(context).viewUnaligned)
                        .toString(),
                  ),
                ),
              const SizedBox(height: 8),
              Wrap(
                spacing: 16,
                runSpacing: 6,
                children: [
                  _metric(
                    appStrings(context).viewFirstSample,
                    _ms(s.estimatedRetainedSampleMs),
                  ),
                  _metric(
                    appStrings(context).viewLargestShortage,
                    worstPiece == null
                        ? appStrings(context).viewUnknown
                        : appStrings(context).viewWorst(
                            (_ms(worstPiece.shortageMs)).toString(),
                            (worstPiece.order + 1).toString(),
                          ),
                  ),
                  _metric(
                    appStrings(context).viewGeneration,
                    _ms(s.generationMs),
                  ),
                  _metric(
                    appStrings(context).viewRetained,
                    _ms(s.retainedAudioMs),
                  ),
                  _metric(
                    appStrings(context).viewRtfName,
                    s.retainedRtf?.toStringAsFixed(3) ??
                        appStrings(context).viewUnknown,
                  ),
                  _metric(
                    appStrings(context).viewLegacy,
                    s.legacyRtf?.toStringAsFixed(3) ??
                        appStrings(context).viewUnknown,
                  ),
                ],
              ),
              const SizedBox(height: 8),
              if (selected != null) ...[
                Text(
                  appStrings(context).viewSelection(
                    (selected.order + 1).toString(),
                    (selected.characters ?? appStrings(context).viewUnknown)
                        .toString(),
                  ),
                ),
                Text(
                  appStrings(context).viewSelectedTiming(
                    (_ms(selected.plannedArrival.offsetMs)).toString(),
                    (appTiming
                            ? appStrings(context).viewAppReceived
                            : appStrings(context).viewCallback)
                        .toString(),
                    (_ms(selected.estimatedArrivalMs)).toString(),
                    (_ms(selected.deadlineMs)).toString(),
                    (_ms(selected.reserveMs)).toString(),
                    (_ms(selected.shortageMs)).toString(),
                  ),
                ),
                Text(
                  appStrings(context).viewStages(
                    (_ms(selected.stages['generate']?.durationMs)).toString(),
                    (_ms(selected.stages['decode']?.durationMs)).toString(),
                    (_ms(selected.deliveredAudioMs)).toString(),
                  ),
                  key: const Key('selected_stage_values'),
                ),
                ExpansionTile(
                  key: const Key('piece_explanation'),
                  title: Text(appStrings(context).viewPieceTiming),
                  subtitle: Text(appStrings(context).viewOverlap),
                  children: [
                    for (final field in explanation.entries)
                      ListTile(
                        dense: true,
                        title: Text(_label(field.key)),
                        subtitle: Text(_label(field.value)),
                      ),
                    ListTile(title: Text(appStrings(context).viewHeadCaveat)),
                  ],
                ),
                if (selectedText != null)
                  Text.rich(
                    TextSpan(
                      children: [
                        TextSpan(text: appStrings(context).viewContext),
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
                  Text(appStrings(context).viewSpanMissing),
              ],
              const SizedBox(height: 8),
              Text(
                appTiming
                    ? appStrings(context).viewAppChart
                    : appStrings(context).viewTracks,
              ),
              Text(
                appStrings(context)
                    .viewScale((readTimingMaxTimelineMs(pieces)).toString()),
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
                        appStrings(context),
                      ),
                    ),
                  ),
                ),
              ),
              SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                child: DataTable(
                  columns: [
                    DataColumn(label: Text(appStrings(context).viewPiece)),
                    DataColumn(label: Text(appStrings(context).viewPlanned)),
                    DataColumn(label: Text(appStrings(context).viewGeneration)),
                    DataColumn(label: Text(appStrings(context).viewDecode)),
                    DataColumn(
                      label: Text(
                        appTiming
                            ? appStrings(context).viewAppReceived
                            : appStrings(context).viewActual,
                      ),
                    ),
                    DataColumn(label: Text(appStrings(context).viewCursor)),
                    DataColumn(label: Text(appStrings(context).viewReserve)),
                    DataColumn(label: Text(appStrings(context).viewShortage)),
                    DataColumn(label: Text(appStrings(context).viewDuration)),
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
              Text(appStrings(context).viewCaveat),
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
    this.strings,
  );
  final AppLocalizations strings;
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
    _label(canvas, strings.viewTimeAxis, Offset(left, 2), 10);
    _label(canvas, strings.viewTimeBars, Offset(left + 145, 2), 10);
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
        strings.viewPieceNumber((p.order + 1).toString()),
        const Offset(6, 0).translate(0, top + 4),
        11,
      );
      final tracks = [
        (
          strings.viewGen,
          p.stages['generate']?.durationMs,
          top + 22,
          dark ? const Color(0xff8fc8ff) : const Color(0xff276fbd),
        ),
        (
          strings.viewDecode,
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
      _label(canvas, strings.viewQueue, Offset(6, top + 50), 9);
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
              ? strings.viewGapMs((p.shortageMs).toString())
              : p.reserveMs == null
              ? strings.viewNoReserve
              : strings.viewReserveMs((p.reserveMs).toString()),
          Offset(end + 5, top + 49),
          9,
        );
      }
      _label(canvas, strings.viewOutput, Offset(6, top + 68), 9);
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
      old.strings != strings ||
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
