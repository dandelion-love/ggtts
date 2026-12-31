import 'l10n/app_localizations.dart';
import 'model_catalog.dart';

/// The catalog's own words are English. These are the releases it describes
/// without an edition, in the display language.
extension on AppLocalizations {
  ({String title, String details})? catalogText(String id) => switch (id) {
    'hk-cantonese-0.6b' => (title: modelSmallTitle, details: modelSmallDetails),
    'hk-cantonese-kitten-tq1' => (
      title: modelKittenTitle,
      details: modelKittenDetails,
    ),
    'voxcpm2-2b-q4k' => (title: modelVoxTitle, details: modelVoxDetails),
    'voxcpm-1.5-0.8b-q4k' => (
      title: modelVoxSmallTitle,
      details: modelVoxSmallDetails,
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

  /// The model without its version and size, which the picker offers apart.
  String displayFamily(AppLocalizations strings) =>
      edition?.family ?? displayTitle(strings);

  String displayDetails(AppLocalizations strings) {
    if (edition == null) {
      final text = strings.catalogText(id);
      if (text == null) return details;
      return [
        text.details,
        '${(sizeBytes / 1000000000).toStringAsFixed(2)} GB',
        if (!requiresVoice)
          voices == 0
              ? strings.modelOwnRecording
              : strings.modelVoiceCount(voices),
      ].join(' · ');
    }
    return [
      if (isDefault)
        strings.modelRecommended
      else if (languages?.missing.contains('cmn') == true)
        strings.modelPrevious
      else if (edition!.bits == 8)
        strings.modelLarger,
      '${(sizeBytes / 1000000000).toStringAsFixed(2)} GB',
      if (!requiresVoice) strings.modelVoiceCount(voices),
    ].join(' · ');
  }

  List<String> listedLanguages(AppLocalizations strings) =>
      edition?.listed.map(strings.readerLanguageName).toList() ?? const [];
}
