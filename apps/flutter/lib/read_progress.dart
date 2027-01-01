import 'l10n/app_localizations.dart';
import 'l10n/app_localizations_en.dart';

/// Progress is based on delivered pieces, independent of audio playback.
String readProgress(
  int count,
  int? total,
  int? endMs,
  int? elapsedMs, {
  AppLocalizations? strings,
}) {
  final text = strings ?? AppLocalizationsEn();
  if (total == null || total < count) {
    return count == 0 ? text.progressGenerating : text.progressPieces(count);
  }
  final progress = text.progressTotal(count, total);
  if (count >= total ||
      elapsedMs == null ||
      endMs == null ||
      // Under a second it would say that nothing is left.
      endMs - elapsedMs < 1000) {
    return progress;
  }
  return text.progressEstimate(
    progress,
    ((endMs - elapsedMs) / 1000).ceil().toString(),
  );
}
