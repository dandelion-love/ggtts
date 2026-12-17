/// Require this read to reach the saved player's output handoff under 1 s.
Duration requireReplayHandoff(int? milliseconds) {
  if (milliseconds == null || milliseconds < 0 || milliseconds >= 1000) {
    throw StateError(
      'Saved replay handoff missing or not under 1 s: $milliseconds ms',
    );
  }
  return Duration(milliseconds: milliseconds);
}

/// Ignore observations left by a prior read.
Duration? currentReplayHandoff(
  int previousReadId,
  (int, Duration)? observation,
) => observation != null && observation.$1 > previousReadId
    ? observation.$2
    : null;
