import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'reader_sheet.dart';

/// What an audiobook is written as: it closes its sheet with `m4b` or `flac`.
class ExportFormatPicker extends StatelessWidget {
  const ExportFormatPicker({super.key, this.book});

  /// The title of the open book, which is the one exported.
  final String? book;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final title = book;
    return SingleChildScrollView(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          ReaderSheetTitle(
            title == null || title.isEmpty
                ? strings.readerExportFormat
                : strings.readerExportBookFormat(title),
          ),
          ListTile(
            key: const Key('export_format_m4b'),
            contentPadding: const EdgeInsets.symmetric(horizontal: 24),
            onTap: () => Navigator.pop(context, 'm4b'),
            title: Text(strings.readerExportM4b),
            subtitle: Text(strings.readerExportM4bHelp),
          ),
          ListTile(
            key: const Key('export_format_flac'),
            contentPadding: const EdgeInsets.symmetric(horizontal: 24),
            onTap: () => Navigator.pop(context, 'flac'),
            title: Text(strings.readerExportFlac),
            subtitle: Text(strings.readerExportFlacHelp),
          ),
          const SizedBox(height: 16),
        ],
      ),
    );
  }
}
