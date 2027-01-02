import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/app_strings.dart';
import 'package:ggtts_app/app_title.dart';
import 'package:ggtts_app/read_feedback.dart';
import 'package:ggtts_app/read_files.dart';
import 'package:ggtts_app/read_language.dart';
import 'package:ggtts_app/render_queue.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:ggtts_app/saved_reads_page.dart';
import 'package:ggtts_app/shared_text_offer.dart';

import 'preview_audio.dart';

part 'phone.g.dart';

typedef _Words = ({
  String shared,
  String draft,
  List<String> passages,
  String note,
});

const _Words _english = (
  shared: 'The last ferry leaves at nine. Please be at the pier by half past eight.',
  draft: 'The passage that was already on the page.',
  passages: [
    'The last ferry leaves at nine.',
    'Bring a lantern, for the harbour wall is dark.',
    'The little grey cat is waiting at home.',
  ],
  note: 'Preview only. Rendering, sharing and feedback are simulated.',
);
const _Words _hongKong = (
  shared: '尾班船九點開，麻煩八點半到碼頭。',
  draft: '頁面上原有嘅文字。',
  passages: ['尾班船九點開。', '記得帶燈籠，海邊好黑。', '隻灰色貓仔喺屋企等緊你。'],
  note: '預覽：生成、分享及意見均為模擬。',
);

const _model = 'preview', _otherModel = 'another';

/// What the Android reader does with other apps and while it is away, on the
/// app's own widgets. Nothing is rendered, shared or sent.
class PhonePreview extends StatelessWidget {
  const PhonePreview({super.key, required this.scenario});

  final PhoneScenario scenario;

  @override
  Widget build(BuildContext context) {
    final hk = Localizations.localeOf(context).languageCode == 'zh';
    final words = hk ? _hongKong : _english;
    // Another language is another story: it starts again.
    final key = ValueKey((scenario, hk));
    return scenario == PhoneScenario.options
        ? _SavedReadsStory(key: key, words: words, hk: hk)
        : _ReaderStory(key: key, scenario: scenario, words: words);
  }
}

/// The app's queue without its file.
class _Queue extends RenderQueue {
  _Queue(this._all) : super(File('/preview/render-queue.json'));
  List<RenderLater> _all;

  @override
  List<RenderLater> get passages => _all;
  @override
  Iterable<RenderLater> get waiting => _all.where((p) => p.error == null);
  @override
  Future<void> load() async {}
  @override
  Future<void> add(RenderLater passage) => _set([..._all, passage]);
  @override
  Future<void> remove(String id) => _set([..._all.where((p) => p.id != id)]);
  @override
  Future<void> retry() => _set([
    for (final p in _all) _passage(p.id, p.text, model: p.model),
  ]);

  Future<void> _set(List<RenderLater> all) async {
    _all = all;
    notifyListeners();
  }
}

RenderLater _passage(
  String id,
  String text, {
  String model = _model,
  String? error,
}) => RenderLater(
  id: id,
  text: text,
  model: model,
  render: const {},
  error: error,
);

class _ReaderStory extends StatefulWidget {
  const _ReaderStory({super.key, required this.scenario, required this.words});

  final PhoneScenario scenario;
  final _Words words;

  @override
  State<_ReaderStory> createState() => _ReaderStoryState();
}

class _ReaderStoryState extends State<_ReaderStory> {
  static const _piece = Duration(seconds: 2);

  late final _text = TextEditingController(
    text: widget.scenario == PhoneScenario.shared ? widget.words.draft : '',
  );
  late String? _shared = widget.scenario == PhoneScenario.shared
      ? widget.words.shared
      : null;
  late final _queue = _Queue(switch (widget.scenario) {
    PhoneScenario.shared || PhoneScenario.options => [],
    PhoneScenario.queue || PhoneScenario.running => [
      for (final (i, text) in widget.words.passages.indexed)
        _passage('$i', text),
    ],
    PhoneScenario.failed => [
      _passage('0', widget.words.passages[0], error: 'failed'),
      _passage('1', widget.words.passages[1], model: _otherModel),
      _passage('2', widget.words.passages[2]),
    ],
  });
  Timer? _timer;
  int _added = 0, _saved = 0;

  @override
  void initState() {
    super.initState();
    if (widget.scenario == PhoneScenario.running) _start();
    _queue.addListener(_changed);
  }

  void _changed() => setState(() {});

  void _start() {
    _saved = 0;
    unawaited(_queue.retry());
    _queue.current = _queue.next(_model)?.id;
    if (_queue.current == null) return;
    _timer = Timer.periodic(_piece, (_) {
      _saved++;
      unawaited(_queue.remove(_queue.current!));
      _queue.current = _queue.next(_model)?.id;
      if (_queue.current == null) _timer!.cancel();
    });
  }

  /// As in the app, the passage in hand goes back into the queue.
  void _stop() {
    _timer?.cancel();
    _queue.current = null;
  }

  void _answer({required bool use}) => setState(() {
    if (use) _text.text = _shared!;
    _shared = null;
  });

  @override
  void dispose() {
    _timer?.cancel();
    _queue.dispose();
    _text.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final theme = Theme.of(context);
    final shared = _shared;
    return Scaffold(
      appBar: AppBar(title: const AppTitle()),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          Text(widget.words.note, style: theme.textTheme.bodySmall),
          const SizedBox(height: 16),
          if (shared != null) ...[
            SharedTextOffer(
              text: shared,
              onUse: () => _answer(use: true),
              onDiscard: () => _answer(use: false),
            ),
            const SizedBox(height: 16),
          ],
          TextField(
            controller: _text,
            minLines: 4,
            maxLines: 12,
            onChanged: (_) => setState(() {}),
            decoration: InputDecoration(
              labelText: strings.readerText,
              filled: true,
              alignLabelWithHint: true,
              border: const OutlineInputBorder(),
            ),
          ),
          Align(
            alignment: AlignmentDirectional.centerEnd,
            child: IconButton(
              tooltip: strings.queueAdd,
              onPressed: _text.text.trim().isEmpty
                  ? null
                  : () => _queue.add(_passage('new${_added++}', _text.text)),
              icon: const Icon(Icons.playlist_add),
            ),
          ),
          if (_queue.passages.isNotEmpty)
            RenderQueueCard(
              queue: _queue,
              model: _model,
              running: _queue.current != null,
              message: (_) => strings.readerReadCouldNotComplete,
              onStart: _start,
              onStop: _stop,
            ),
          if (_queue.current == null && _saved > 0) ...[
            const SizedBox(height: 16),
            Text(strings.queueDone(_saved)),
          ],
        ],
      ),
    );
  }
}

/// The app's own page on reads that are only listed.
class _SavedReadsStory extends StatefulWidget {
  const _SavedReadsStory({super.key, required this.words, required this.hk});

  final _Words words;
  final bool hk;

  @override
  State<_SavedReadsStory> createState() => _SavedReadsStoryState();
}

class _SavedReadsStoryState extends State<_SavedReadsStory> {
  late final Directory _dir = Directory.systemTemp.createTempSync(
    'ggtts-widgetbook-',
  );
  // Each says that it is 20 seconds long; the simulated audio plays nothing.
  String _clip(int i) =>
      (File('${_dir.path}/$i.flac')..writeAsBytesSync(previewClip)).path;
  late final _library = _Library(_dir, [
    for (final (i, text) in widget.words.passages.indexed)
      SavedRead(
        id: '$i',
        text: text,
        options: {readLanguageOption: widget.hk ? 'yue' : 'en'},
        audioPath: _clip(i),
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
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Expanded(
        child: SavedReadsPage(
          library: _library,
          files: const _Files(),
          feedback: const _Feedback(),
          createAudio: () => PreviewAudio(failOpen: false),
        ),
      ),
      Material(
        child: SafeArea(
          top: false,
          child: Padding(
            padding: const EdgeInsets.all(16),
            child: Text(
              widget.words.note,
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ),
        ),
      ),
    ],
  );
}

class _Library extends SavedReads {
  _Library(super.root, this._reads);
  final List<SavedRead> _reads;

  @override
  Future<List<SavedRead>> list() async => [..._reads];
  @override
  Future<List<PendingReadInfo>> completedPending() async => const [];
  @override
  Future<int> upgradeAudioLayout() async => 0;
  @override
  Future<void> delete(SavedRead read) async =>
      _reads.removeWhere((r) => r.id == read.id);
}

class _Files extends ReadFiles {
  const _Files();

  @override
  Future<bool> canSaveToMusic() async => true;
  @override
  Future<void> share(SavedRead read) async {}
  @override
  Future<void> shareFeedback(SavedRead read, String feedback) async {}
  @override
  Future<String> saveToMusic(SavedRead read) async => 'ggtts ${read.id}.flac';
}

class _Feedback extends ReadFeedback {
  const _Feedback();

  @override
  Future<bool> open(SavedRead read) async {
    ReadFeedback.fileOf(read).writeAsBytesSync(const []);
    return true;
  }

  @override
  Future<void> forget(SavedRead read) async {}
}
