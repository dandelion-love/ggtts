import 'package:flutter_test/flutter_test.dart';

import '../integration_test/replay_check.dart';

void main() {
  test('rejects stale and absent observations', () {
    const elapsed = Duration(milliseconds: 500);
    expect(currentReplayHandoff(7, null), isNull);
    expect(currentReplayHandoff(7, (7, elapsed)), isNull);
    expect(currentReplayHandoff(7, (6, elapsed)), isNull);
    expect(currentReplayHandoff(7, (8, elapsed)), elapsed);
  });
  test('requires this replay handoff strictly below one second', () {
    expect(requireReplayHandoff(999), const Duration(milliseconds: 999));
    for (final value in <int?>[null, -1, 1000, 1200]) {
      expect(() => requireReplayHandoff(value), throwsStateError);
    }
  });
}
