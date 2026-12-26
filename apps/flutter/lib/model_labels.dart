import 'l10n/app_localizations.dart';
import 'model_catalog.dart';

/// The same release identity on the picker, reader, download and licences.
/// Older libraries supply only a display title. Keep that title intact.
extension ModelLabels on PublishedModel {
  String displayTitle(
    AppLocalizations strings, {
    bool compact = false,
    bool stacked = false,
  }) {
    final e = edition;
    if (e == null) return title;
    final precision = strings.modelPrecision(e.bits);
    final name = '${e.family} ${e.version}';
    final variant = e.listed.length > 1
        ? '$precision · ${strings.modelMultilingual}'
        : precision;
    if (compact) return '${e.version} · $variant · ${e.family}';
    return [name, variant].join(stacked ? '\n' : ' · ');
  }

  String displayDetails(AppLocalizations strings) {
    if (edition == null) return details;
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
