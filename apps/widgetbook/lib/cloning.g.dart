// Generated from docs/journeys/cloning.json. Do not edit.
part of 'cloning_preview.dart';

const cloningComponent = 'Cloning';

enum CloningScenario {
  picker('Open the Voice menu'),
  library('Choose a recording method'),
  guided('Read a guided prompt'),
  importClip('Pair audio with text'),
  denied('Recover from denied access'),
  review('Review the words and consent'),
  saved('Select a saved reference'),
  missing('Keep a reference after failure'),
  reset('Return to a model voice');

  const CloningScenario(this.title);

  final String title;
}
