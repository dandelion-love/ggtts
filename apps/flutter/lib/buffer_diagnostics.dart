/// Coherent callback-observed software totals. Durations are derived from
/// frames, not hardware presentation; saturation bits mean at least the value.
class BufferDiagnostics {
  const BufferDiagnostics(
    this.entries,
    this.releases,
    this.gatedFrames,
    this.missingFrames,
    this.flags,
  );
  static BufferDiagnostics? tryParse(Object? value) {
    if (value is! List ||
        value.length != 5 ||
        value.any((v) => v is! int || v < 0 || v > 0xffffffff))
      return null;
    final v = value.cast<int>();
    if (v[4] > 15) return null;
    return BufferDiagnostics(v[0], v[1], v[2], v[3], v[4]);
  }

  final int entries, releases, gatedFrames, missingFrames, flags;
  String _count(int value, int bit) =>
      flags & (1 << bit) != 0 ? 'at least $value' : '$value';
  String get label =>
      'Software callbacks: ${_count(entries, 0)} gate entries, ${_count(releases, 1)} releases, ${_count(gatedFrames, 2)} gated-silence frames, ${_count(missingFrames, 3)} missing frames. Not hardware or audible underruns.';
  @override
  bool operator ==(Object other) =>
      other is BufferDiagnostics &&
      entries == other.entries &&
      releases == other.releases &&
      gatedFrames == other.gatedFrames &&
      missingFrames == other.missingFrames &&
      flags == other.flags;
  @override
  int get hashCode =>
      Object.hash(entries, releases, gatedFrames, missingFrames, flags);
}
