import 'dart:convert';
import 'dart:io';
import 'dart:math';

/// The story id every binding render derives its chunk seeds from
/// (`ggtts_load::binding::STORY`). A chunk's seed is
/// `seed_of(story, index, text, draw, salt)`, so a pinned voice records this
/// rule beside its seed: the same seed reproduces the voice only under it.
const bindingStoryId = 'ggtts-binding';

/// A voice the reader kept (#1308): the model it was heard on, the speaker or
/// clip voice, the read's seed (`render.seed_salt`), and the voice description
/// (`render.instruction`, #1372) when the model takes one.
class PinnedVoice {
  const PinnedVoice({
    required this.name,
    required this.model,
    required this.seed,
    this.speaker,
    this.clipName,
    this.clipPath,
    this.anchorPath,
    this.description,
    this.storyId = bindingStoryId,
  });

  final String name, model;
  final int seed;

  /// The built-in speaker, or null for the model's default voice.
  final String? speaker;

  /// The clip voice, when the voice was cloned from a saved clip.
  final String? clipName, clipPath;

  /// The narrator the read set, on a model that anchors a read with no voice
  /// (#1328): given to the read when this pin is chosen.
  final String? anchorPath;

  /// The voice description the voice was heard with, or null for none.
  final String? description;
  final String storyId;

  /// Pins are values: a reload of the store gives new instances of the same
  /// pins, and the reader must still find the one it chose.
  @override
  bool operator ==(Object other) =>
      other is PinnedVoice &&
      other.name == name &&
      other.model == model &&
      other.seed == seed &&
      other.speaker == speaker &&
      other.clipName == clipName &&
      other.clipPath == clipPath &&
      other.anchorPath == anchorPath &&
      other.description == description &&
      other.storyId == storyId;

  @override
  int get hashCode => Object.hash(
    name,
    model,
    seed,
    speaker,
    clipName,
    clipPath,
    anchorPath,
    description,
    storyId,
  );

  PinnedVoice renamed(String to) => PinnedVoice(
    name: to,
    model: model,
    seed: seed,
    speaker: speaker,
    clipName: clipName,
    clipPath: clipPath,
    anchorPath: anchorPath,
    description: description,
    storyId: storyId,
  );

  Map<String, Object?> toJson() => {
    'name': name,
    'model': model,
    'seed': seed,
    if (speaker != null) 'speaker': speaker,
    if (clipName != null) 'clip_name': clipName,
    if (clipPath != null) 'clip_path': clipPath,
    if (anchorPath != null) 'anchor_path': anchorPath,
    if (description != null) 'description': description,
    'story_id': storyId,
  };

  /// Null for a record this version cannot use, so one bad entry never hides
  /// the rest.
  static PinnedVoice? fromJson(Object? json) {
    if (json is! Map) return null;
    final name = json['name'], model = json['model'], seed = json['seed'];
    final story = json['story_id'] ?? bindingStoryId;
    if (name is! String || name.trim().isEmpty) return null;
    if (model is! String || seed is! int || seed < 0 || story is! String) {
      return null;
    }
    String? text(String key) =>
        json[key] is String ? json[key] as String : null;
    return PinnedVoice(
      name: name,
      model: model,
      seed: seed,
      speaker: text('speaker'),
      clipName: text('clip_name'),
      clipPath: text('clip_path'),
      anchorPath: text('anchor_path'),
      description: text('description'),
      storyId: story,
    );
  }
}

/// Where pinned voices are kept.
abstract class PinnedVoiceStore {
  Future<List<PinnedVoice>> list();
  Future<void> save(List<PinnedVoice> voices);
}

class FilePinnedVoiceStore implements PinnedVoiceStore {
  FilePinnedVoiceStore(this.file);
  final File file;

  @override
  Future<List<PinnedVoice>> list() async {
    try {
      final json = jsonDecode(await file.readAsString());
      final voices = json is Map ? json['voices'] : null;
      if (voices is! List) return [];
      return voices.map(PinnedVoice.fromJson).whereType<PinnedVoice>().toList();
    } on FileSystemException {
      return [];
    } on FormatException {
      return [];
    }
  }

  @override
  Future<void> save(List<PinnedVoice> voices) async {
    await file.parent.create(recursive: true);
    final temporary = File('${file.path}.tmp');
    await temporary.writeAsString(
      jsonEncode({
        'format': 'ggtts-pinned-voices/1',
        'voices': [for (final voice in voices) voice.toJson()],
      }),
      flush: true,
    );
    await temporary.rename(file.path);
  }
}

class MemoryPinnedVoiceStore implements PinnedVoiceStore {
  MemoryPinnedVoiceStore([List<PinnedVoice> voices = const []])
    : voices = [...voices];
  List<PinnedVoice> voices;

  @override
  Future<List<PinnedVoice>> list() async => [...voices];

  @override
  Future<void> save(List<PinnedVoice> voices) async =>
      this.voices = [...voices];
}

/// A new read seed, from 1 to 999999 and never [current].
int rollSeed(Random random, {int? current}) {
  while (true) {
    final seed = random.nextInt(999999) + 1;
    if (seed != current) return seed;
  }
}

/// The pinned voices of [model], in the order they were kept.
List<PinnedVoice> pinnedFor(List<PinnedVoice> voices, String? model) => [
  for (final voice in voices)
    if (model != null && voice.model == model) voice,
];
