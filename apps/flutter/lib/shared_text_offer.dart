import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';

/// Text that another app gave the reader, waiting for a choice: nothing of the
/// page is replaced before it.
class SharedTextOffer extends StatelessWidget {
  const SharedTextOffer({
    super.key,
    required this.text,
    this.onUse,
    this.onDiscard,
  });
  final String text;
  final VoidCallback? onUse, onDiscard;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final start = String.fromCharCodes(text.runes.take(120));
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          strings.readerSharedPreview(
            text.runes.length > 120 ? '$start...' : start,
          ),
          key: const Key('shared_text_preview'),
        ),
        Wrap(
          children: [
            TextButton(
              onPressed: onUse,
              child: Text(strings.readerUseSharedText),
            ),
            TextButton(
              onPressed: onDiscard,
              child: Text(strings.readerDiscardSharedText),
            ),
          ],
        ),
      ],
    );
  }
}
