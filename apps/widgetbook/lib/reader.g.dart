// Generated from docs/journeys/reader.json. Do not edit.
part of 'reader_preview.dart';

const readerComponent = 'Reader';

enum ReaderScenario {
  input('Enter text'),
  speak('Speak live'),
  render('Render silently'),
  completedSpeak('Completed Speak'),
  completedRender('Completed Render'),
  stop('Stop and recover'),
  playbackError('Playback error and retry');

  const ReaderScenario(this.title);

  final String title;
}
