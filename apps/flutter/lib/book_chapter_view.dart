import 'package:material_ui/material_ui.dart';
import 'package:flutter/rendering.dart'
    show ScrollDirection, RenderObject, RenderEditable, RenderAbstractViewport;

class _ChapterPart {
  const _ChapterPart(this.text, this.start, this.paragraphEnd);
  final String text;
  final int start;
  final bool paragraphEnd;
}

/// Removes visibility bookkeeping as lazy list children leave the tree, so
/// browsing a long chapter does not retain a key for every visited paragraph.
class _TrackedPart extends StatefulWidget {
  const _TrackedPart({super.key, required this.onDispose, required this.child});
  final VoidCallback onDispose;
  final Widget child;
  @override
  State<_TrackedPart> createState() => _TrackedPartState();
}

class _TrackedPartState extends State<_TrackedPart> {
  @override
  void dispose() {
    widget.onDispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

/// Lazily lays out a chapter and can follow a verified UTF-16 chunk range.
class BookChapterView extends StatefulWidget {
  const BookChapterView({
    super.key,
    required this.text,
    this.highlightStart,
    this.highlightEnd,
    this.onUserBrowse,
  });
  final String text;
  final int? highlightStart, highlightEnd;
  final VoidCallback? onUserBrowse;

  @override
  State<BookChapterView> createState() => _BookChapterViewState();
}

class _BookChapterViewState extends State<BookChapterView> {
  final _scroll = ScrollController();
  final _keys = <int, GlobalKey>{};
  late List<_ChapterPart> _pieces;
  int _seekGeneration = 0;

  @override
  void initState() {
    super.initState();
    _pieces = _split(widget.text);
    _scheduleFollow();
  }

  @override
  void didUpdateWidget(covariant BookChapterView oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.text != widget.text) {
      _pieces = _split(widget.text);
      _keys.clear();
      final text = widget.text;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted || widget.text != text || !_scroll.hasClients) return;
        // Following has its own seek; otherwise a newly opened book starts at
        // the beginning rather than inheriting the previous book's offset.
        if (widget.highlightStart == null || widget.highlightEnd == null) {
          _scroll.jumpTo(0);
        }
      });
    }
    if (oldWidget.text != widget.text ||
        oldWidget.highlightStart != widget.highlightStart ||
        oldWidget.highlightEnd != widget.highlightEnd) {
      _scheduleFollow();
    }
  }

  @override
  void dispose() {
    _seekGeneration++;
    _scroll.dispose();
    super.dispose();
  }

  static List<_ChapterPart> _split(String text) {
    const limit = 4000;
    final result = <_ChapterPart>[];
    var start = 0;
    while (start < text.length) {
      final newline = text.indexOf('\n', start);
      final paragraphEnd = newline < 0 ? text.length : newline;
      if (start == paragraphEnd) result.add(_ChapterPart('', start, true));
      while (start < paragraphEnd) {
        var end = (start + limit).clamp(start, paragraphEnd);
        if (end < paragraphEnd && end > start) {
          final boundary = text
              .substring(start, end)
              .lastIndexOf(RegExp(r'\s'));
          if (boundary >= limit ~/ 2) end = start + boundary + 1;
          final previous = text.codeUnitAt(end - 1),
              next = text.codeUnitAt(end);
          if (previous >= 0xd800 &&
              previous <= 0xdbff &&
              next >= 0xdc00 &&
              next <= 0xdfff) {
            end--;
          }
        }
        result.add(
          _ChapterPart(text.substring(start, end), start, end == paragraphEnd),
        );
        start = end;
      }
      start = paragraphEnd + 1;
    }
    return result;
  }

  void _scheduleFollow() {
    final generation = ++_seekGeneration;
    final start = widget.highlightStart, end = widget.highlightEnd;
    if (start == null ||
        end == null ||
        start < 0 ||
        end <= start ||
        start >= widget.text.length) {
      return;
    }
    var first = 0, last = _pieces.length;
    while (first < last) {
      final middle = (first + last) ~/ 2;
      if (_pieces[middle].start <= start) {
        first = middle + 1;
      } else {
        last = middle;
      }
    }
    final target = first - 1;
    if (target < 0 ||
        start >= _pieces[target].start + _pieces[target].text.length) {
      return;
    }
    var low = 0.0, high = double.infinity;
    void seek(int remaining) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted ||
            generation != _seekGeneration ||
            !_scroll.hasClients ||
            remaining <= 0) {
          return;
        }
        final targetContext = _keys[target]?.currentContext;
        final targetRender = targetContext?.findRenderObject();
        if (targetRender != null) {
          RenderEditable? editable;
          void findEditable(RenderObject object) {
            if (editable != null) return;
            if (object is RenderEditable) {
              editable = object;
            } else {
              object.visitChildren(findEditable);
            }
          }

          findEditable(targetRender);
          final textRender = editable;
          final viewport = textRender == null
              ? null
              : RenderAbstractViewport.maybeOf(textRender);
          if (textRender != null && viewport != null) {
            final caret = textRender.getLocalRectForCaret(
              TextPosition(offset: start - _pieces[target].start),
            );
            final offset = viewport
                .getOffsetToReveal(textRender, .25, rect: caret)
                .offset
                .clamp(
                  _scroll.position.minScrollExtent,
                  _scroll.position.maxScrollExtent,
                );
            _scroll.animateTo(
              offset,
              duration: const Duration(milliseconds: 180),
              curve: Curves.ease,
            );
            return;
          }
          _scroll.position.ensureVisible(
            targetRender,
            alignment: .25,
            duration: const Duration(milliseconds: 180),
          );
          return;
        }
        final attached = _keys.entries
            .where((e) => e.value.currentContext != null)
            .map((e) => e.key)
            .toList();
        if (attached.isEmpty) return;
        attached.sort();
        high = high.isFinite ? high : _scroll.position.maxScrollExtent;
        if (target > attached.last) {
          low = _scroll.offset;
        } else if (target < attached.first) {
          high = _scroll.offset;
        } else {
          return;
        }
        if ((high - low).abs() < 1) return;
        _scroll.jumpTo((low + high) / 2);
        seek(remaining - 1);
      });
    }

    seek(24);
  }

  @override
  Widget build(BuildContext context) =>
      NotificationListener<UserScrollNotification>(
        onNotification: (notice) {
          if (notice.direction != ScrollDirection.idle &&
              widget.onUserBrowse != null) {
            _seekGeneration++;
            widget.onUserBrowse!();
          }
          return false;
        },
        child: ListView.builder(
          controller: _scroll,
          itemCount: _pieces.length,
          itemBuilder: (context, index) {
            final part = _pieces[index];
            final start = widget.highlightStart, end = widget.highlightEnd;
            final from = start == null
                ? 0
                : (start - part.start).clamp(0, part.text.length);
            final to = end == null
                ? 0
                : (end - part.start).clamp(0, part.text.length);
            final style = Theme.of(context).textTheme.bodyLarge
                ?.copyWith(height: 1.6);
            final highlighted = start != null && end != null && from < to;
            final key = _keys.putIfAbsent(index, GlobalKey.new);
            return _TrackedPart(
              key: key,
              onDispose: () {
                if (identical(_keys[index], key)) _keys.remove(index);
              },
              child: Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 720),
                  child: Padding(
                    padding: EdgeInsets.only(
                      bottom: part.paragraphEnd ? 12 : 0,
                    ),
                    child: SizedBox(
                      width: double.infinity,
                      child: highlighted
                          ? SelectableText.rich(
                              key: const Key('active_spoken_text'),
                              TextSpan(
                                style: style,
                                children: [
                                  TextSpan(text: part.text.substring(0, from)),
                                  TextSpan(
                                    text: part.text.substring(from, to),
                                    style: TextStyle(
                                      backgroundColor: Theme.of(context)
                                          .colorScheme
                                          .secondaryContainer,
                                    ),
                                  ),
                                  TextSpan(text: part.text.substring(to)),
                                ],
                              ),
                            )
                          : SelectableText(part.text, style: style),
                    ),
                  ),
                ),
              ),
            );
          },
        ),
      );
}
