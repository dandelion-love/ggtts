import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';

/// A book on the reader's page (#1561): its title and menu, the chapter bar,
/// how far the reading goes, and the text with nothing around it.
class BookReadingView extends StatelessWidget {
  const BookReadingView({
    super.key,
    required this.title,
    this.menu,
    this.onFocus,
    this.notices = const [],
    required this.chapters,
    required this.scope,
    this.following,
    required this.text,
    this.textHeight,
    this.footer,
  });
  final String title;
  final Widget? menu;
  final VoidCallback? onFocus;

  /// What needs a decision before the book, such as an unfinished export.
  final List<Widget> notices;
  final Widget chapters, scope, text;

  /// What the page follows while it reads.
  final Widget? following;

  /// Null: the share of the screen that leaves the play area in view.
  final double? textHeight;
  final Widget? footer;

  static double heightOn(BuildContext context) =>
      (MediaQuery.sizeOf(context).height * .52).clamp(240.0, 600.0);

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    return Column(
      key: const Key('book_block'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(
              child: Text(
                title.isEmpty ? strings.readerYourBook : title,
                style: Theme.of(context).textTheme.titleLarge,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
              ),
            ),
            IconButton(
              key: const Key('enter_focus'),
              tooltip: strings.readerFocus,
              onPressed: onFocus,
              icon: const Icon(Icons.fullscreen),
            ),
            ?menu,
          ],
        ),
        ...notices,
        const SizedBox(height: 4),
        chapters,
        scope,
        ?following,
        const SizedBox(height: 8),
        SizedBox(
          key: const Key('text_block'),
          height: textHeight ?? heightOn(context),
          child: text,
        ),
        ?footer,
      ],
    );
  }
}

/// What is done to a whole book, beside its title. Without an open [book] only
/// the export is left, which asks for one.
class PageMenu extends StatelessWidget {
  const PageMenu({
    super.key,
    required this.book,
    this.exports = true,
    this.onExport,
    this.exportWhy,
    this.changes = true,
    this.onChange,
    this.onClose,
  });
  final bool book;

  /// Whether this system exports books, and opens others.
  final bool exports, changes;

  /// A null callback turns its line off, and [exportWhy] says why.
  final VoidCallback? onExport, onChange, onClose;
  final String? exportWhy;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    return PopupMenuButton<VoidCallback>(
      key: const Key('page_menu'),
      tooltip: book ? strings.readerBookMenu : strings.readerMore,
      onSelected: (action) => action(),
      itemBuilder: (context) => [
        if (exports)
          PopupMenuItem(
            key: const Key('export_book'),
            enabled: onExport != null,
            value: onExport,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(strings.readerExportAudiobook),
                if (exportWhy case final why? when onExport == null)
                  Text(
                    why,
                    key: const Key('export_why'),
                    style: Theme.of(context).textTheme.bodySmall,
                  ),
              ],
            ),
          ),
        if (book && changes)
          PopupMenuItem(
            key: const Key('change_book'),
            enabled: onChange != null,
            value: onChange,
            child: Text(strings.readerChangeBook),
          ),
        if (book)
          PopupMenuItem(
            key: const Key('close_book'),
            enabled: onClose != null,
            value: onClose,
            child: Text(strings.readerCloseBook),
          ),
      ],
    );
  }
}

/// Whether the reading goes on to the end of the book, and how many chapters
/// have audio, in one short row under the chapter bar.
class ReadingScope extends StatelessWidget {
  const ReadingScope({
    super.key,
    required this.chapters,
    required this.withAudio,
    required this.toEnd,
    required this.keptGigabytes,
    this.onToEnd,
  });
  final int chapters, withAudio, keptGigabytes;
  final bool toEnd;
  final ValueChanged<bool>? onToEnd;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final small = Theme.of(context).textTheme.bodySmall;
    return Wrap(
      spacing: 12,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        if (chapters > 1)
          FilterChip(
            key: const Key('read_to_end'),
            label: Text(strings.readerReadToEnd),
            tooltip: toEnd ? null : strings.readerThisChapterHint,
            selected: toEnd,
            onSelected: onToEnd,
          ),
        if (withAudio > 0)
          Text(
            strings.readerChaptersWithAudio(withAudio, chapters),
            key: const Key('chapters_audio'),
            style: small,
          ),
        if (toEnd && chapters > 1)
          Text(
            strings.readerAllChaptersHint(keptGigabytes),
            key: const Key('read_to_end_limit'),
            style: small,
          ),
      ],
    );
  }
}
