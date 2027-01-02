import 'l10n/app_localizations.dart';
import 'model_catalog.dart';

/// The catalog's own words are English. These are the releases it describes
/// without an edition, in the display language.
extension on AppLocalizations {
  ({
    String title,
    String name,
    String languages,
    String? voice,
    List<String> notes,
  })?
  catalogText(String id) => switch (id) {
    'hk-cantonese-0.6b' => (
      title: modelSmallTitle,
      name: 'Qwen3-TTS 0.6B',
      languages: readerLanguageName('yue'),
      voice: null,
      notes: [modelPreRelease, modelMoreErrors],
    ),
    'hk-cantonese-kitten-tq1' => (
      title: modelKittenTitle,
      name: 'Kitten-TTS 2',
      languages: readerLanguageName('yue'),
      voice: modelVoiceFile,
      notes: const [],
    ),
    'voxcpm2-2b-q4k' => (
      title: modelVoxTitle,
      name: 'VoxCPM2 2B',
      languages: modelMultilingual,
      voice: modelOwnRecording,
      notes: const [],
    ),
    'voxcpm-1.5-0.8b-q4k' => (
      title: modelVoxSmallTitle,
      name: 'VoxCPM 1.5 0.8B',
      languages: modelChineseEnglish,
      voice: modelRecordingText,
      notes: const [],
    ),
    _ => null,
  };
}

/// The same release identity on the picker, reader, download and licences.
/// Older libraries supply only a display title. Keep that title intact.
extension ModelLabels on PublishedModel {
  String displayTitle(
    AppLocalizations strings, {
    bool compact = false,
    bool stacked = false,
  }) {
    final e = edition;
    if (e == null) return strings.catalogText(id)?.title ?? title;
    final precision = strings.modelPrecision(e.bits);
    final name = '${e.family} ${e.version}';
    final variant = e.listed.length > 1
        ? '$precision · ${strings.modelMultilingual}'
        : precision;
    if (compact) return '${e.family} ${e.version}';
    return [name, variant].join(stacked ? '\n' : ' · ');
  }

  /// The model's name alone: what it speaks, its version and its size are
  /// [pills] on the picker's card, in the same place for every model (#1514).
  String displayName(AppLocalizations strings) =>
      edition?.family ?? strings.catalogText(id)?.name ?? title;

  /// Short facts for the picker, in one order for every model: languages,
  /// download size, voices, then what sets the model apart. With [exact], the
  /// version and size of the file are said too.
  List<String> pills(AppLocalizations strings, {bool exact = false}) {
    final text = strings.catalogText(id);
    final e = edition;
    return [
      if (e != null && e.listed.length > 1)
        strings.modelLanguageCount(e.listed.length)
      else if (text != null)
        text.languages
      else if (e != null)
        strings.readerLanguageName('yue'),
      '${(sizeBytes / 1000000000).toStringAsFixed(2)} GB',
      if (text?.voice case final voice?)
        voice
      else if (requiresVoice)
        strings.modelVoiceFile
      else
        voices == 0
            ? strings.modelOwnRecording
            : strings.modelVoiceCount(voices),
      if (exact && e != null) ...[e.version, strings.modelPrecision(e.bits)],
      if (isDefault)
        strings.modelRecommended
      else if (languages?.missing.contains('cmn') == true && e != null)
        strings.modelPrevious
      else if (e?.bits == 8)
        strings.modelLarger,
      if (text != null)
        ...text.notes
      // A release this app has no words for keeps the catalogue's.
      else if (e == null && !isDefault && description.isNotEmpty)
        ...description.split(' · '),
    ];
  }

  List<String> listedLanguages(AppLocalizations strings) =>
      edition?.listed.map(strings.readerLanguageName).toList() ?? const [];
}
