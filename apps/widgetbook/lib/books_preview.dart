import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/app_strings.dart';
import 'package:ggtts_app/book_chapter_view.dart';
import 'package:ggtts_app/book_reading_view.dart';
import 'package:ggtts_app/chapter_picker.dart';
import 'package:ggtts_app/completed_read_player.dart';
import 'package:ggtts_app/export_format_picker.dart';
import 'package:ggtts_app/read_progress.dart';
import 'package:ggtts_app/reader_dock.dart';
import 'package:ggtts_app/reader_focus_view.dart';
import 'package:ggtts_app/reader_sheet.dart';

import 'preview_audio.dart';
import 'preview_frame.dart';

part 'books.g.dart';

typedef _Book = ({String title, List<(String, String)> chapters});

// The storybooks of the emulator walk (apps/flutter/tool/storybooks.json).
const _Book _english = (
  title: 'The Lantern Cat',
  chapters: [
    (
      'Contents',
      'The words in this book.\nThe harbour at night.\nThe cat comes home.',
    ),
    (
      'Words to know',
      'A harbour is a safe place for boats.\n'
          'A lantern is a lamp that you can carry.',
    ),
    (
      'The harbour',
      'Every evening a small grey cat carried a lantern along the harbour '
          'wall.',
    ),
    ('Home', 'The last little boat followed her light all the way home.'),
  ],
);
const _Book _hongKong = (
  title: '燈籠貓',
  chapters: [
    ('目錄', '海邊嘅夜晚。\n返屋企。'),
    ('生字', '燈籠係可以拎住行嘅燈。'),
    ('海邊', '隻貓仔拎住燈籠行去海邊。'),
    ('返屋企', '啲船跟住燈光返屋企。'),
  ],
);

/// The reader's page with a storybook open, on the app's own chapter bar, list,
/// text and player. Reading is simulated.
class BooksPreview extends StatefulWidget {
  const BooksPreview({super.key, required this.scenario});

  final BooksScenario scenario;

  @override
  State<BooksPreview> createState() => _BooksPreviewState();
}

class _BooksPreviewState extends State<BooksPreview> {
  static const _piece = Duration(milliseconds: 1500);
  static const _pieces = 4;

  final _audio = <int>{};
  late final Directory _dir = Directory.systemTemp.createTempSync(
    'ggtts-widgetbook-',
  );
  // The player reads the clip's length; the simulated audio plays none of it.
  late final String _fixture = (File(
    '${_dir.path}/preview.fixture',
  )..writeAsBytesSync(previewClip)).path;
  var _player = GlobalKey<CompletedReadPlayerState>();
  Timer? _timer;
  int _chapter = 0;
  int? _reading;
  bool _silent = false, _full = false, _toEnd = false, _paused = false;
  int _done = 0;

  @override
  void initState() {
    super.initState();
    switch (widget.scenario) {
      case BooksScenario.open:
        break;
      case BooksScenario.search:
        _audio.addAll([2, 3]);
      case BooksScenario.restart:
        _begin(silent: false);
      case BooksScenario.audio:
        _audio.addAll([2, 3]);
        _chapter = 2;
      case BooksScenario.fullScreen:
        _audio.add(2);
        _chapter = 2;
        _full = true;
      case BooksScenario.rendering:
        _chapter = 2;
        _begin(silent: true);
    }
  }

  void _begin({required bool silent}) {
    _timer?.cancel();
    _reading = _chapter;
    _silent = silent;
    _done = 0;
    _paused = false;
    _timer = Timer.periodic(_piece, (timer) {
      if (_paused) return;
      setState(() {
        if (++_done < _pieces) return;
        timer.cancel();
        _audio.add(_reading!);
        _reading = null;
      });
    });
  }

  void _pause() => setState(() => _paused = !_paused);

  void _stop() {
    _timer?.cancel();
    setState(() => _reading = null);
  }

  /// As the reader does (#1520): what sounds goes along, a render stays.
  Future<void> _choose(int index) async {
    if (index == _chapter) return;
    final player = _player.currentState;
    final sounding = player?.sounding == true;
    if (sounding) await player!.interrupt();
    if (!mounted) return;
    final goes = sounding || (_reading != null && !_silent);
    setState(() {
      _chapter = index;
      _player = GlobalKey<CompletedReadPlayerState>();
      if (!goes) return;
      _timer?.cancel();
      _reading = null;
      if (!_audio.contains(index)) _begin(silent: false);
    });
    if (!goes || _reading != null) return;
    WidgetsBinding.instance.addPostFrameCallback(
      (_) => _player.currentState?.play(),
    );
  }

  Future<void> _list(List<String> titles) async {
    final index = await showReaderSheet<int>(
      context,
      builder: (_) => ChapterPicker(
        titles: titles,
        selected: _chapter,
        withAudio: {..._audio},
      ),
    );
    if (mounted && index != null) await _choose(index);
  }

  @override
  void dispose() {
    _timer?.cancel();
    if (_dir.existsSync()) _dir.deleteSync(recursive: true);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final theme = Theme.of(context);
    final colors = theme.colorScheme;
    final hk = Localizations.localeOf(context).languageCode == 'zh';
    final book = hk ? _hongKong : _english;
    final titles = [for (final (title, _) in book.chapters) title];
    final bar = ChapterBar(
      titles: titles,
      chapter: _chapter,
      hasAudio: _audio.contains(_chapter),
      quiet: _full,
      onChoose: _choose,
      onList: () => _list(titles),
    );
    final text = BookChapterView(text: book.chapters[_chapter].$2);
    final played = _reading == null && _audio.contains(_chapter);
    final reading = _reading != null;
    void speak() => setState(() => _begin(silent: false));
    void render() => setState(() => _begin(silent: true));
    final fold = FoldPlayerButton(onPressed: () {});
    final player = played
        ? CompletedReadPlayer(
            key: _player,
            path: _fixture,
            enabled: true,
            createAudio: () => PreviewAudio(failOpen: false),
            trailing: [if (!_full) fold],
          )
        : null;
    final characters = text.text.characters.length;
    if (_full) {
      return PreviewFrame(
        child: ReaderFocusView(
          text: text,
          notices: [?player],
          controls: played
              ? null
              : FocusControls(
                  idle: !reading,
                  onSpeak: speak,
                  onRender: render,
                  pauses: reading && !_silent,
                  paused: _paused,
                  onPause: _pause,
                  stops: reading,
                  onStop: _stop,
                ),
          position: FocusPosition(
            reading && !_silent
                ? readProgress(_done, _pieces, null, null, strings: strings)
                : strings.readerCharacters(characters),
          ),
          chapters: bar,
          onLeave: () => setState(() => _full = false),
        ),
      );
    }
    final bottom = ReaderDock(
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(16, 16, 16, 12),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ReaderActivity(
              buttons: reading
                  ? null
                  : ReaderPlayButtons(
                      playLeads: played,
                      onSpeak: speak,
                      onRender: render,
                    ),
              row: reading,
              fold: fold,
              children: [
                if (reading) ...[
                  ReadControls(
                    onStop: _stop,
                    heard: !_silent,
                    paused: _paused,
                    onPause: _pause,
                  ),
                  ReaderStatus(
                    _silent
                        ? strings.readerRenderPiece(_done + 1, _pieces)
                        : _paused
                        ? strings.readerPaused
                        : strings.readerReadingStatus,
                    busy: true,
                  ),
                ],
              ],
            ),
            ?player,
            if (reading && _silent)
              ReaderProgressBar(
                share: _done / _pieces,
                label: strings.readerRenderingAudio,
              ),
          ],
        ),
      ),
    );
    return PreviewFrame(
      child: Scaffold(
        backgroundColor: colors.surface,
        appBar: previewAppBar(),
        body: SingleChildScrollView(
                padding: const EdgeInsets.all(16),
                child: BookReadingView(
                  title: book.title,
                  menu: PageMenu(
                    book: true,
                    onExport: () => unawaited(
                      showReaderSheet<String>(
                        context,
                        builder: (_) => ExportFormatPicker(book: book.title),
                      ),
                    ),
                    onChange: () {},
                    onClose: () {},
                  ),
                  onFocus: () => setState(() => _full = true),
                  chapters: bar,
                  scope: ReadingScope(
                    chapters: titles.length,
                    withAudio: _audio.length,
                    toEnd: _toEnd,
                    keptGigabytes: 1,
                    onToEnd: (on) => setState(() => _toEnd = on),
                  ),
                  text: text,
                  footer: Text(
                    _toEnd
                        ? strings.readerChapterCharacters(characters)
                        : strings.readerCurrentChapterCharacters(characters),
                    style: theme.textTheme.bodySmall,
                  ),
                ),
              ),
        bottomNavigationBar: bottom,
      ),
    );
  }
}
