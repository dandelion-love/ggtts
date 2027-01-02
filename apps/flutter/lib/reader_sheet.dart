import 'dart:math';

import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';

/// Opens a list as a sheet from the bottom (#1563): a drag handle on a phone,
/// and no wider than is easy to read on a desktop.
Future<T?> showReaderSheet<T>(
  BuildContext context, {
  required WidgetBuilder builder,
}) => showModalBottomSheet<T>(
  context: context,
  isScrollControlled: true,
  useSafeArea: true,
  showDragHandle: true,
  constraints: const BoxConstraints(maxWidth: 640),
  builder: builder,
);

/// The height a long list takes in a sheet, above the keyboard.
double readerSheetHeight(BuildContext context) {
  final screen = MediaQuery.sizeOf(context).height;
  final left = screen - MediaQuery.viewInsetsOf(context).bottom - 120;
  return max(200, min(screen * .7, left));
}

/// A sheet's title and the button that closes it.
class ReaderSheetTitle extends StatelessWidget {
  const ReaderSheetTitle(this.title, {super.key});
  final String title;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(24, 0, 12, 8),
    child: Row(
      children: [
        Expanded(
          child: Semantics(
            header: true,
            child: Text(title, style: Theme.of(context).textTheme.titleLarge),
          ),
        ),
        IconButton(
          key: const Key('sheet_close'),
          tooltip: appStrings(context).viewClose,
          onPressed: () => Navigator.pop(context),
          icon: const Icon(Icons.close),
        ),
      ],
    ),
  );
}
