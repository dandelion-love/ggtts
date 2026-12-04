/// A position reported by one controlled output session, in its submitted PCM
/// frames. This is not available from the software queue used by miniaudio.
class PresentationObservation {
  const PresentationObservation(this.head, this.submitted, this.paused);
  final int head, submitted;
  final bool paused;
}

/// Snapshot only a stable running or paused session. Reading the head first
/// means a concurrent write cannot make it appear ahead of a stale submitted
/// count. The native backend must independently detect route changes.
PresentationObservation? observePresentation({
  required int Function() state,
  required int Function() head,
  required int Function() submitted,
}) {
  try {
    final before = state();
    if (before != 1 && before != 2) return null;
    final position = head();
    final accepted = submitted();
    if (state() != before || position < 0 || accepted < position) return null;
    return PresentationObservation(position, accepted, before == 2);
  } catch (_) {
    return null;
  }
}
