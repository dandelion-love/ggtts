import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/presentation_observation.dart';

void main() {
  test('samples head before accepted writes and checks a stable session', () {
    final order = <String>[];
    final sample = observePresentation(
      state: () {
        order.add('state');
        return 1;
      },
      head: () {
        order.add('head');
        return 20;
      },
      submitted: () {
        order.add('submitted');
        return 30;
      },
    )!;
    expect(order, ['state', 'head', 'submitted', 'state']);
    expect((sample.head, sample.submitted, sample.paused), (20, 30, false));
    expect(
      observePresentation(
        state: () => 2,
        head: () => 20,
        submitted: () => 30,
      )!.paused,
      isTrue,
    );
  });
  test('refuses changed, stopped, impossible and failed observations', () {
    var count = 0;
    expect(
      observePresentation(
        state: () => ++count == 1 ? 1 : 2,
        head: () => 1,
        submitted: () => 2,
      ),
      isNull,
    );
    expect(
      observePresentation(state: () => 3, head: () => 1, submitted: () => 2),
      isNull,
    );
    expect(
      observePresentation(state: () => 1, head: () => 3, submitted: () => 2),
      isNull,
    );
    expect(
      observePresentation(
        state: () => 1,
        head: () => throw StateError('route lost'),
        submitted: () => 2,
      ),
      isNull,
    );
  });
}
