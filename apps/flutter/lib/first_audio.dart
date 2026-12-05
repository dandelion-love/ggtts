/// First audio is the first nonempty PCM write the software output accepted
/// (`PcmQueue`'s first handoff), stamped on the read worker at that push with
/// the monotonic `Timeline` clock. It is not device presentation or audible
/// playback, and it is not model readiness: the read start it is measured from
/// comes before the model load, which the reader reports separately.
///
/// Returns the time from [startUs] (the read start, `Timeline.now` on the UI
/// isolate) to [monoUs] (the push, `Timeline.now` on the worker). A missing,
/// non-integer or out-of-range stamp (before the start, or after [nowUs])
/// returns [fallback], the UI clock when the message arrived, which is later
/// than the push by the message's delivery time.
Duration? firstAudioAfter({
  required int? startUs,
  required Object? monoUs,
  required int nowUs,
  Duration? fallback,
}) {
  if (startUs == null || monoUs is! int) return fallback;
  if (monoUs < startUs || monoUs > nowUs) return fallback;
  return Duration(microseconds: monoUs - startUs);
}
