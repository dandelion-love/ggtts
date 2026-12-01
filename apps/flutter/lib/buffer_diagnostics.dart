/// Coherent callback-observed software counters packed by the native session.
/// Maximal fields are saturated (at least that many). These are not audible underruns.
class BufferDiagnostics {
  const BufferDiagnostics(
    this.gateEntries,
    this.gateReleases,
    this.shortfallCallbacks,
  );
  factory BufferDiagnostics.fromPacked(int value) {
    if (value < 0 || value > 0xffffffff)
      throw ArgumentError.value(value, 'value');
    return BufferDiagnostics(
      value & 0xff,
      (value >> 8) & 0xff,
      (value >> 16) & 0xffff,
    );
  }
  final int gateEntries, gateReleases, shortfallCallbacks;
  String _count(int value, int max) =>
      value == max ? 'at least $max' : '$value';
  String get label =>
      'Software callback observations: ${_count(gateEntries, 255)} gate entries, ${_count(gateReleases, 255)} gate releases, ${_count(shortfallCallbacks, 65535)} active shortfall callbacks. Not audible underruns.';
}
