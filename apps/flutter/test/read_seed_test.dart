import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/read_options.dart';

void main() {
  test('the read seed is render.seed_salt, written as its digits', () {
    final render = renderOptions(readSeed: 51)['render'] as Map;
    expect(render['seed_salt'], '51');
    expect(readSeedSalt(908), '908');
  });

  test('another read seed gives another render document', () {
    expect(
      renderOptions(readSeed: 51)['render'],
      isNot(renderOptions(readSeed: 908)['render']),
    );
  });

  test('no read seed keeps the saved salt, or none', () {
    expect(
      (renderOptions()['render'] as Map).containsKey('seed_salt'),
      isFalse,
    );
    expect(
      (renderOptions(
            saved: {
              'render': {'seed_salt': 'kept'},
            },
          )['render']
          as Map)['seed_salt'],
      'kept',
    );
  });

  test('a negative read seed is refused', () {
    expect(() => renderOptions(readSeed: -1), throwsArgumentError);
  });
}
