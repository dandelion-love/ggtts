import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import 'read_timing.dart';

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
    final pieces = s.pieces;
    final selected = pieces.isEmpty
        ? null
        : pieces[_selected.clamp(0, pieces.length - 1)];
    final plannedChars = pieces.fold<int>(0, (n, p) => n + (p.characters ?? 0));
    final inputRunes = widget.inputText.runes.toList(growable: false);
    final spansValid =
        pieces.isNotEmpty &&
        pieces.every(
          (p) => p.sourceStartChar != null && p.sourceEndChar != null,
        ) &&
        pieces.last.sourceEndChar! <= inputRunes.length;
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
    final worst = pieces.fold<int?>(
      null,
      (n, p) => n == null || (p.shortageMs ?? 0) > n ? p.shortageMs : n,
    );
    return Card(
      key: const Key('playback_diagnostics_panel'),
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                'Playback diagnostics',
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
                'Clock origin: ${s.clockOrigin}. Estimated playback; presentation and audible speech onset are unknown.',
              ),
              if (s.appClockMs.isNotEmpty)
                Text(
                  'App clock from read tap: model ready ${_ms(s.appClockMs['model_ready'])} · first software callback ${_ms(s.appClockMs['first_software_callback'])}. Pipeline clock is separate and unaligned.',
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
                  _metric('Longest unplanned wait', _ms(worst)),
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
                  'Planned arrival ${selected.plannedArrival.offsetMs == null ? 'Unknown' : _ms(selected.plannedArrival.offsetMs)} · Actual arrival ${_ms(selected.estimatedArrivalMs)} · Deadline ${_ms(selected.deadlineMs)} · Reserve ${_ms(selected.reserveMs)} · Shortage ${_ms(selected.shortageMs)}',
                ),
                Text(
                  'Generate ${_ms(selected.stages['generate']?.durationMs)} · Decode ${_ms(selected.stages['decode']?.durationMs)} · Delivered ${_ms(selected.deliveredAudioMs)}',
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
              Semantics(
                label: 'Timeline of estimated deadlines and observed delivery arrivals. Use the table to inspect values.',
                child: SizedBox(
                  height: (pieces.length.clamp(1, 6) * 30).toDouble(),
                  child: CustomPaint(
                    size: Size(
                      double.infinity,
                      (pieces.length.clamp(1, 6) * 30).toDouble(),
                    ),
                    painter: _TimingChartPainter(pieces),
                  ),
                ),
              ),
              SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                child: DataTable(
                  columns: const [
                    DataColumn(label: Text('Piece')),
                    DataColumn(label: Text('Planned arrival')),
                    DataColumn(label: Text('Generation')),
                    DataColumn(label: Text('Decode')),
                    DataColumn(label: Text('Actual arrival')),
                    DataColumn(label: Text('Deadline')),
                    DataColumn(label: Text('Reserve')),
                    DataColumn(label: Text('Shortage')),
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
  _TimingChartPainter(this.pieces);
  final List<ReadTimingPiece> pieces;

  @override
  void paint(Canvas canvas, Size size) {
    if (pieces.isEmpty) return;
    final maxTime = pieces.fold<int>(
      1,
      (m, p) => [
        m,
        p.deadlineMs ?? 0,
        p.estimatedArrivalMs ?? 0,
      ].reduce((a, b) => a > b ? a : b),
    );
    final scale = size.width / maxTime;
    final paint = Paint()..strokeWidth = 2;
    for (var i = 0; i < pieces.length && i < 6; i++) {
      final y = (i + 0.5) * size.height / pieces.length;
      final p = pieces[i];
      if (p.deadlineMs != null) {
        paint.color = const Color(0xff59697a);
        canvas.drawLine(
          Offset(p.deadlineMs! * scale, y - 7),
          Offset(p.deadlineMs! * scale, y + 7),
          paint,
        );
      }
      if (p.estimatedArrivalMs != null) {
        paint.color = const Color(0xff14796f);
        canvas.drawCircle(Offset(p.estimatedArrivalMs! * scale, y), 5, paint);
      }
      if (p.shortageMs != null &&
          p.shortageMs! > 0 &&
          p.deadlineMs != null &&
          p.estimatedArrivalMs != null) {
        paint.color = const Color(0xffbb4b24);
        canvas.drawLine(
          Offset(p.deadlineMs! * scale, y),
          Offset(p.estimatedArrivalMs! * scale, y),
          paint,
        );
      }
    }
  }

  @override
  bool shouldRepaint(covariant _TimingChartPainter old) => old.pieces != pieces;
}
