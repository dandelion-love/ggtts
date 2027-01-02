import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/app_strings.dart';
import 'package:ggtts_app/export_format_picker.dart';
import 'package:ggtts_app/reader_sheet.dart';

import 'preview_frame.dart';

part 'export.g.dart';

/// The list of audiobook formats, as the book's menu opens it.
class ExportPreview extends StatelessWidget {
  const ExportPreview({super.key, required this.scenario});
  final ExportScenario scenario;

  @override
  Widget build(BuildContext context) => PreviewFrame(
    child: Navigator(
      onGenerateRoute: (_) => MaterialPageRoute<void>(
        builder: (context) => Scaffold(
          appBar: previewAppBar(),
          body: const Center(child: _Opener()),
        ),
      ),
    ),
  );
}

class _Opener extends StatefulWidget {
  const _Opener();

  @override
  State<_Opener> createState() => _OpenerState();
}

class _OpenerState extends State<_Opener> {
  String? _format;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) => _open());
  }

  Future<void> _open() async {
    if (!mounted) return;
    final hk = Localizations.localeOf(context).languageCode == 'zh';
    final format = await showReaderSheet<String>(
      context,
      builder: (_) =>
          ExportFormatPicker(book: hk ? '燈籠貓' : 'The Lantern Cat'),
    );
    if (mounted) setState(() => _format = format);
  }

  @override
  Widget build(BuildContext context) => Column(
    mainAxisSize: MainAxisSize.min,
    children: [
      if (_format case final format?) Text(format.toUpperCase()),
      TextButton(
        onPressed: _open,
        child: Text(appStrings(context).readerExportAudiobook),
      ),
    ],
  );
}
