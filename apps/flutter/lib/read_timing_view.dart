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
  });

  final ReadTimingSnapshot snapshot;
  final String inputText;
  final String language;
  final String voice;
  final String decoder;
  final bool audioAvailable;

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
    final totalChars = pieces.fold<int>(0, (n, p) => n + (p.characters ?? 0));
    final spansValid =
        pieces.isNotEmpty &&
        pieces.every((p) => p.characters != null) &&
        totalChars == widget.inputText.runes.length;
    final selectedText = spansValid && selected != null
        ? String.fromCharCodes(
            widget.inputText.runes
                .skip(
                  pieces
                      .take(_selected)
                      .fold<int>(0, (n, p) => n + p.characters!),
                )
                .take(selected.characters!),
          )
        : null;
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
                '${widget.language} · ${totalChars == 0 ? 'Length unavailable' : '$totalChars characters'} · ${pieces.length} pieces',
              ),
              const Text(
                'Input: current reader text · source metadata unavailable.',
              ),
              Text(
                'Voice ${widget.voice} · Decoder ${widget.decoder} · ${widget.audioAvailable ? 'Saved audio available' : 'Saved audio unavailable'}',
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
                  Text(
                    'Planned text: $selectedText',
                    key: const Key('selected_planned_text'),
                  )
                else
                  const Text(
                    'Planned text unavailable: offsets do not match this input.',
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
                          DataCell(Text('${pieces[i].order + 1}')),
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
