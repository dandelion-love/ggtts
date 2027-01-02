// Generated from docs/journeys/phone.json. Do not edit.
part of 'phone_preview.dart';

const phoneComponent = 'Phone';

enum PhoneScenario {
  shared('Text from another app'),
  queue('A queue that waits'),
  running('A queue that runs'),
  failed('A passage that failed'),
  options('Read options');

  const PhoneScenario(this.title);

  final String title;
}
