/// Progress is based on delivered pieces, independent of audio playback.
String readProgress(int count, int? total, int? endMs, int? elapsedMs) {
  if (total == null || total < count) {
    return count == 0
        ? 'Generating audio…'
        : '$count ${count == 1 ? 'piece' : 'pieces'}';
  }
  return [
    'Piece $count of $total',
    if (count < total &&
        elapsedMs != null &&
        endMs != null &&
        endMs > elapsedMs)
      'about ${((endMs - elapsedMs) / 1000).toStringAsFixed(1)} s left to generate',
  ].join(' · ');
}
