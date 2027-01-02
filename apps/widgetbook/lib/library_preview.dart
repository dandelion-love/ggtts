import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/read_language.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:ggtts_app/saved_reads_page.dart';

import 'preview_audio.dart';
import 'preview_frame.dart';
import 'preview_library.dart';

part 'library.g.dart';

const _english = ['A walk along the harbour.', 'The lantern was still warm.'];
const _hongKong = ['沿住海旁散步。', '燈籠仲係暖嘅。'];

/// The app's own Saved reads, with two reads or none.
class LibraryPreview extends StatelessWidget {
  const LibraryPreview({super.key, required this.scenario});
  final LibraryScenario scenario;

  @override
  Widget build(BuildContext context) {
    final hk = Localizations.localeOf(context).languageCode == 'zh';
    // Another language is another story: it starts again.
    return PreviewFrame(
      child: _Library(
        key: ValueKey((scenario, hk)),
        language: hk ? 'yue' : 'en',
        texts: switch (scenario) {
          LibraryScenario.empty => const [],
          LibraryScenario.play => hk ? _hongKong : _english,
        },
      ),
    );
  }
}

class _Library extends StatefulWidget {
  const _Library({super.key, required this.texts, required this.language});
  final List<String> texts;
  final String language;

  @override
  State<_Library> createState() => _LibraryState();
}

class _LibraryState extends State<_Library> {
  late final Directory _dir = Directory.systemTemp.createTempSync(
    'ggtts-widgetbook-',
  );
  late final _library = PreviewLibrary(_dir, [
    for (final (i, text) in widget.texts.indexed)
      SavedRead(
        id: '$i',
        text: text,
        options: {readLanguageOption: widget.language},
        // It says that it is 20 seconds long; the simulated audio is silent.
        audioPath: (File(
          '${_dir.path}/$i.flac',
        )..writeAsBytesSync(previewClip)).path,
        missing: false,
        savedAt: DateTime(2027, 1, 2, 9, 30 - i),
      ),
  ]);

  @override
  void dispose() {
    if (_dir.existsSync()) _dir.deleteSync(recursive: true);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => PreviewPage(
    child: SavedReadsPage(
      library: _library,
      files: const PreviewShare(),
      feedback: const PreviewFeedback(),
      createAudio: () => PreviewAudio(failOpen: false),
    ),
  );
}
