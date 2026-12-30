/// The resolver reports progress for one file at a time. An install into a
/// shared folder knows the [whole] model's.
class DownloadProgress {
  const DownloadProgress(
    this.completedMb,
    this.totalMb,
    this.percent,
    this.speedMb, {
    this.whole = false,
  });
  final double completedMb;
  final double totalMb;
  final int percent;
  final double speedMb;
  final bool whole;

  static DownloadProgress? parse(String notice) {
    final match = RegExp(
      r'^[^:]*: ([0-9]+(?:\.[0-9]+)?) of ([0-9]+(?:\.[0-9]+)?) MB \(([0-9]+)%\), ([0-9]+(?:\.[0-9]+)?) MB/s$',
    ).firstMatch(notice);
    if (match == null) return null;
    final current = double.tryParse(match[1]!);
    final total = double.tryParse(match[2]!);
    final percent = int.tryParse(match[3]!);
    final speed = double.tryParse(match[4]!);
    if (current == null ||
        total == null ||
        percent == null ||
        speed == null ||
        !current.isFinite ||
        !total.isFinite ||
        !speed.isFinite ||
        total <= 0 ||
        current > total + 1 ||
        percent > 100) {
      return null;
    }
    return DownloadProgress(current, total, percent, speed);
  }
}

/// Keep large transfers from rebuilding the reader on every I/O block while
/// still showing the start and completion of each individual file.
class DownloadProgressThrottle {
  DownloadProgressThrottle({this.interval = const Duration(milliseconds: 250)});
  final Duration interval;
  Object? _file;
  Duration? _last;

  bool shouldShow(Object file, int received, int total, Duration now) {
    if (received < 0 || total <= 0 || received > total || now.isNegative) {
      return false;
    }
    final previous = _last;
    if (_file != file ||
        previous == null ||
        now < previous ||
        received == total ||
        now - previous >= interval) {
      _file = file;
      _last = now;
      return true;
    }
    return false;
  }
}
