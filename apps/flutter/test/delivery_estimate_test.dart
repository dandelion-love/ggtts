import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/delivery_estimate.dart';
import 'package:ggtts_app/playback_timeline.dart';
import 'package:ggtts_app/read_progress.dart';
import 'package:ggtts_app/l10n/app_localizations_zh.dart';

void main() {
  test('playback starts with the first piece and every gap is a wait', () {
    final m = DeliveryEstimate.of(const [
      DeliveryTiming(3000, 2000), // arrives 3 s, plays 3-5
      DeliveryTiming(1000, 4000), // arrives 4 s, plays 5-9
      DeliveryTiming(7000, 1000), // arrives 11 s: 2 s wait, plays 11-12
      DeliveryTiming(500, 1000, holdMs: 400), // arrives 11.5, hold 12-12.4
    ]);
    expect(m.pieces.map((p) => p.arrivalMs), [3000, 4000, 11000, 11500]);
    expect(m.pieces.map((p) => p.playStartMs), [3000, 5000, 11000, 12400]);
    expect(m.pieces.map((p) => p.waitMs), [0, 0, 2000, 0]);
    expect(m.pieces.map((p) => p.holdMs), [0, 0, 0, 400]);
    expect((m.waitMs, m.holdMs, m.playEndMs), (2000, 400, 13400));
    // A hold that the audio arrives late for: the wait is only the excess.
    final late = DeliveryEstimate.of(const [
      DeliveryTiming(1000, 1000),
      DeliveryTiming(2000, 1000, holdMs: 500),
    ]);
    expect(late.pieces.last.waitMs, 500);
    expect(late.pieces.last.holdMs, 500);
  });

  test('Hong Kong Chinese progress keeps both counts and the estimate', () {
    final text = AppLocalizationsZhHantHk();
    expect(
      readProgress(2, 5, 4500, 1000, strings: text),
      '第 2 / 5 個片段 · 約需 4 秒完成生成',
    );
    expect(readProgress(1, null, null, null, strings: text), '1 個片段');
  });

  test('plan progress hides stale totals and expired estimates', () {
    expect(
      readProgress(0, 3, 4500, 1000),
      'Piece 0 of 3 · about 4 s left to generate',
    );
    expect(readProgress(2, 3, 4500, 6000), 'Piece 2 of 3');
    expect(readProgress(2, 3, 4500, 4200), 'Piece 2 of 3');
    expect(readProgress(3, 3, 4500, 1000), 'Piece 3 of 3');
    expect(readProgress(4, 3, null, null), '4 pieces');
    expect(readProgress(0, null, null, null), 'Generating audio…');
    expect(readProgress(1, null, null, null), '1 piece');
  });
}
