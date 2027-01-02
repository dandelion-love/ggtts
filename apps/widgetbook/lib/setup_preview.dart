import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/app_strings.dart';
import 'package:ggtts_app/model_onboarding_card.dart';

import 'preview_frame.dart';
import 'reader_preview.dart';

part 'setup.g.dart';

/// The reader before its first voice. Download counts up to a voice that is
/// ready, which opens the reader's page, and Stop shows what the card says then.
class SetupPreview extends StatefulWidget {
  const SetupPreview({super.key, required this.scenario});
  final SetupScenario scenario;

  @override
  State<SetupPreview> createState() => _SetupPreviewState();
}

class _SetupPreviewState extends State<SetupPreview> {
  static const _size = 1820;
  Timer? _timer;
  int? _percent;
  bool _stopped = false, _ready = false;

  void _download() {
    setState(() {
      _percent = 0;
      _stopped = _ready = false;
    });
    _timer = Timer.periodic(const Duration(milliseconds: 400), (timer) {
      setState(() => _percent = _percent! + 10);
      if (_percent! < 100) return;
      timer.cancel();
      setState(() {
        _percent = null;
        _ready = true;
      });
    });
  }

  void _stop() {
    _timer?.cancel();
    setState(() {
      _percent = null;
      _stopped = true;
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    // With a voice the card has done its work, and the reader's page is there.
    if (_ready) return const ReaderPreview(scenario: ReaderScenario.input);
    final strings = appStrings(context);
    final percent = _percent;
    return PreviewFrame(
      child: Scaffold(
        appBar: previewAppBar(),
        body: SingleChildScrollView(
          padding: const EdgeInsets.all(16),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 560),
              child: ModelOnboardingCard(
                model: 'Qwen3-TTS 1.7B',
                size: strings.readerModelSize('1.82'),
                notice: _stopped ? strings.readerSetupStopped : null,
                progress: percent == null
                    ? null
                    : (
                        status: strings.readerDownloadingModel,
                        share: percent / 100,
                        percent: '$percent%',
                        size: strings.readerDownloadWhole(
                          '${_size * percent ~/ 100}',
                          '$_size',
                        ),
                        speed: null,
                      ),
                stopLabel: strings.readerStopDownload,
                onStop: _stop,
                actionLabel: strings.readerDownloadModel,
                onAction: _download,
                onUseFolder: () {},
                onChooseModel: () {},
              ),
            ),
          ),
        ),
      ),
    );
  }
}
