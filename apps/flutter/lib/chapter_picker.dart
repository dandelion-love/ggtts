import 'app_strings.dart';
import 'reader_sheet.dart';

import 'package:material_ui/material_ui.dart';

/// A searchable table of contents whose rows are built only as they appear.
class ChapterPicker extends StatefulWidget {
  const ChapterPicker({
    super.key,
    required this.titles,
    required this.selected,
    this.withAudio = const {},
  });
  final List<String> titles;
  final int selected;

  /// The chapters that have a recording, which the list says.
  final Set<int> withAudio;

  @override
  State<ChapterPicker> createState() => _ChapterPickerState();
}

class _ChapterPickerState extends State<ChapterPicker> {
  String _query = '';
  ScrollController? _scroll;

  double get _rowHeight =>
      72 * MediaQuery.textScalerOf(context).scale(1).clamp(1.0, 3.0);

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _scroll ??= ScrollController(
      initialScrollOffset:
          widget.selected.clamp(0, widget.titles.length) * _rowHeight,
    );
  }

  @override
  void dispose() {
    _scroll?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final terms = _query.trim().toLowerCase();
    final matches = <int>[
      for (var i = 0; i < widget.titles.length; i++)
        if (terms.isEmpty ||
            widget.titles[i].toLowerCase().contains(terms) ||
            '${i + 1}'.contains(terms))
          i,
    ];
    return Padding(
      padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
      child: SizedBox(
        height: readerSheetHeight(context),
        child: Column(
          children: [
            ReaderSheetTitle(appStrings(context).viewChapters),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 24),
              child: TextField(
                key: const Key('chapter_search'),
                decoration: InputDecoration(
                  prefixIcon: const Icon(Icons.search),
                  hintText: appStrings(context).viewSearch,
                ),
                onChanged: (value) {
                  setState(() => _query = value);
                  WidgetsBinding.instance.addPostFrameCallback((_) {
                    if (!mounted ||
                        _query != value ||
                        _scroll?.hasClients != true) {
                      return;
                    }
                    final offset = value.trim().isEmpty
                        ? widget.selected.clamp(0, widget.titles.length) *
                              _rowHeight
                        : 0.0;
                    _scroll!.jumpTo(
                      offset.clamp(0.0, _scroll!.position.maxScrollExtent),
                    );
                  });
                },
              ),
            ),
            const SizedBox(height: 12),
            Expanded(
              child: matches.isEmpty
                  ? Center(child: Text(appStrings(context).viewNoChapters))
                  : ListView.builder(
                      key: const Key('chapter_list'),
                      controller: _scroll,
                      itemExtent: _rowHeight,
                      itemCount: matches.length,
                      itemBuilder: (context, row) {
                        final index = matches[row];
                        return ListTile(
                          key: ValueKey('chapter_option_$index'),
                          leading: Text('${index + 1}'),
                          title: Text(
                            widget.titles[index],
                            maxLines: widget.withAudio.contains(index) ? 1 : 2,
                            overflow: TextOverflow.ellipsis,
                          ),
                          subtitle: widget.withAudio.contains(index)
                              ? Text(
                                  appStrings(context).viewChapterHasAudio,
                                  key: ValueKey('chapter_audio_$index'),
                                  maxLines: 1,
                                )
                              : null,
                          selected: index == widget.selected,
                          trailing: index == widget.selected
                              ? const Icon(Icons.check)
                              : null,
                          onTap: () => Navigator.of(context).pop(index),
                        );
                      },
                    ),
            ),
          ],
        ),
      ),
    );
  }
}

/// The chapter's name, which opens the list, between previous and next. The
/// reader shows it above the text, and [quiet] in full screen.
class ChapterBar extends StatelessWidget {
  const ChapterBar({
    super.key,
    required this.titles,
    required this.chapter,
    required this.hasAudio,
    required this.onChoose,
    required this.onList,
    this.quiet = false,
  });
  final List<String> titles;
  final int chapter;
  final bool hasAudio, quiet;
  final ValueChanged<int> onChoose;
  final VoidCallback onList;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final icon = Icon(
      hasAudio ? Icons.headphones_outlined : Icons.menu_book_outlined,
    );
    final label = Text(
      strings.readerChapterNumber(chapter + 1, titles.length, titles[chapter]),
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
    );
    return Row(
      children: [
        IconButton(
          tooltip: strings.readerPreviousChapter,
          onPressed: chapter > 0 ? () => onChoose(chapter - 1) : null,
          icon: const Icon(Icons.chevron_left),
        ),
        Expanded(
          child: quiet
              ? TextButton.icon(
                  key: const Key('focus_chapter'),
                  onPressed: onList,
                  icon: icon,
                  label: label,
                )
              : OutlinedButton.icon(
                  key: const Key('chapter'),
                  onPressed: onList,
                  icon: icon,
                  label: label,
                ),
        ),
        IconButton(
          tooltip: strings.readerNextChapter,
          onPressed: chapter + 1 < titles.length
              ? () => onChoose(chapter + 1)
              : null,
          icon: const Icon(Icons.chevron_right),
        ),
      ],
    );
  }
}
