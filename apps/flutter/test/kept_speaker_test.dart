import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/main.dart';

void main() {
  const names = ['a', 'b', 'c'];

  test('a voice picked on the page survives Save settings', () {
    expect(
      keptSpeaker(
        picked: true,
        current: 'b',
        saved: 'a',
        savedBefore: 'a',
        names: names,
      ),
      'b',
    );
  });

  test('Model default picked on the page survives too', () {
    expect(
      keptSpeaker(
        picked: true,
        current: null,
        saved: 'a',
        savedBefore: 'a',
        names: names,
      ),
      isNull,
    );
  });

  test(
    'a picked voice the new model no longer lists falls back to the saved one',
    () {
      expect(
        keptSpeaker(
          picked: true,
          current: 'z',
          saved: 'a',
          savedBefore: 'a',
          names: names,
        ),
        'a',
      );
    },
  );

  test('a changed saved voice wins over the page choice', () {
    expect(
      keptSpeaker(
        picked: true,
        current: 'b',
        saved: 'c',
        savedBefore: 'a',
        names: names,
      ),
      'c',
    );
  });

  test('with nothing picked, the saved voice is used, as on first start', () {
    expect(
      keptSpeaker(
        picked: false,
        current: 'b',
        saved: 'a',
        savedBefore: null,
        names: names,
      ),
      'a',
    );
    expect(
      keptSpeaker(
        picked: false,
        current: null,
        saved: '',
        savedBefore: null,
        names: names,
      ),
      isNull,
    );
  });
}
