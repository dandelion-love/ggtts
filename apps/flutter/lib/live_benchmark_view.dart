import 'app_strings.dart';

import 'package:material_ui/material_ui.dart';

import 'live_benchmark.dart';

/// Selectable saved benchmark reads. The caller opens the exact saved read,
/// while fixture lookup here keeps the displayed length tied to its source.
class LiveBenchmarkReadList extends StatelessWidget {
  const LiveBenchmarkReadList({
    super.key,
    required this.reads,
    required this.profile,
    required this.onOpen,
  });

  final List<LiveRead> reads;
  final LiveBenchmarkProfile? profile;
  final ValueChanged<LiveRead> onOpen;

  @override
  Widget build(BuildContext context) => ListView.builder(
    key: const Key('benchmark-read-list'),
    itemCount: reads.length,
    itemBuilder: (context, index) {
      final read = reads[index];
      final fixture = profile?.order
          .where((text) => text.id == read.id)
          .firstOrNull;
      final actualLength = fixture?.text.runes.length;
      return ListTile(
        key: Key('benchmark-read-${read.id}'),
        title: Text(
          appStrings(context).viewAttempt(
            (read.id).toString(),
            (read.attempt ?? index + 1).toString(),
          ),
        ),
        subtitle: Text(
          appStrings(context).viewFixtureSummary(
            (fixture == null
                    ? appStrings(context).viewMissingFixture
                    : appStrings(context).viewFixture(fixture.id))
                .toString(),
            (actualLength == null
                    ? appStrings(context).viewMissingLength
                    : appStrings(context).viewLength(actualLength.toString()))
                .toString(),
            (read.completed
                    ? appStrings(context).viewComplete
                    : appStrings(context).viewIncomplete)
                .toString(),
            (read.timingTraceStatus).toString(),
            (read.timingUnavailableReason == null
                    ? ''
                    : ' · ${read.timingUnavailableReason}')
                .toString(),
          ),
        ),
        trailing: const Icon(Icons.chevron_right),
        onTap: fixture == null || read.timingTraceStatus != 'captured'
            ? null
            : () => onOpen(read),
      );
    },
  );
}
