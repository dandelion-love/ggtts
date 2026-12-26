/// Which language the reader reads in (#1391): what a loaded model speaks, what
/// the person chose, and what a read sends. Pure functions over the engine's own
/// statements, with no widget and no file.
library;

/// One row of a model's language table, as a capability statement and a
/// catalogue entry list it under `languages`.
class ModelLanguage {
  const ModelLanguage({
    required this.code,
    required this.id,
    required this.askedAs,
    this.isDefault = false,
  });

  /// The value to ask for it by: the first of [askedAs].
  final String code;

  /// The row.
  final int id;

  /// Every value of `load.language` that prompts with this row.
  final List<String> askedAs;

  /// Whether a load that names no language prompts with this row.
  final bool isDefault;
}

/// What a model states about its languages: the four `languages` keys of a
/// capability statement, or of a release in the catalogue.
class ModelLanguages {
  const ModelLanguages({
    this.spoken = const [],
    this.missing = const {},
    this.unchecked = const {},
  });

  /// The languages the file declares, in the file's order.
  final List<ModelLanguage> spoken;

  /// The values the model refuses.
  final Set<String> missing;

  /// The values it may have: the file has a release's size and has not been
  /// compared with it.
  final Set<String> unchecked;

  /// The statement in [json], or null when it has none (an older library) or
  /// one this app cannot read. Never an error: a model without it still loads.
  static ModelLanguages? parse(Map? json) {
    final rows = json?['languages'];
    if (rows is! List) return null;
    final spoken = <ModelLanguage>[];
    for (final row in rows) {
      if (row is! Map) return null;
      final code = row['code'], id = row['id'], asked = row['asked_as'];
      if (code is! String ||
          code.isEmpty ||
          id is! int ||
          asked is! List ||
          asked.any((value) => value is! String)) {
        return null;
      }
      spoken.add(
        ModelLanguage(
          code: code,
          id: id,
          askedAs: List.unmodifiable(asked.cast<String>()),
          isDefault: row['default'] == true,
        ),
      );
    }
    final missing = _codes(json!['languages_missing']);
    final unchecked = _codes(json['languages_unchecked']);
    if (missing == null || unchecked == null) return null;
    return ModelLanguages(
      spoken: List.unmodifiable(spoken),
      missing: missing,
      unchecked: unchecked,
    );
  }

  static Set<String>? _codes(Object? list) {
    if (list == null) return const {};
    if (list is! List) return null;
    final codes = <String>{};
    for (final row in list) {
      final code = row is Map ? row['code'] : null;
      if (code is! String) return null;
      codes.add(code);
    }
    return codes;
  }
}

/// One entry of the reading language list. [code] names it to the person and
/// is what a choice is stored as. It is not always the code a read sends.
typedef LanguageEntry = ({
  String code,

  /// Choosing it means choosing nothing: a language only the saved settings
  /// name, which the model's own list does not hold.
  bool clears,
});

enum LanguageStopKind {
  /// The model does not have the chosen language.
  missing,

  /// The file has a Chinese row and does not say which Chinese it is, so that
  /// may be the chosen one.
  unsaid,

  /// The same, on a file with the size of a release that it has not been
  /// compared with.
  unchecked,

  /// The model cannot be told a language, so it may read in another.
  cannotTell,

  /// An audiobook begun in the language cannot go on in it: the model does not
  /// have it, does not say so, or takes no language.
  startedIn,
}

/// Why nothing was read or exported, and the language it is about.
class LanguageStop {
  const LanguageStop(this.kind, this.code, {this.inNewer = false});

  final LanguageStopKind kind;
  final String code;

  /// The model does not have the language, and the release that is an update of
  /// it has (#1428).
  final bool inNewer;

  /// Whether the person may go on all the same.
  bool get mayGoOn => kind == LanguageStopKind.cannotTell;

  @override
  bool operator ==(Object other) =>
      other is LanguageStop &&
      other.kind == kind &&
      other.code == code &&
      other.inNewer == inNewer;

  @override
  int get hashCode => Object.hash(kind, code, inNewer);

  @override
  String toString() =>
      'LanguageStop(${kind.name}, $code${inNewer ? ', in the newer' : ''})';
}

/// The reading language on the loaded model.
class ReadLanguage {
  const ReadLanguage({
    this.selectable = false,
    this.entries = const [],
    this.shown,
    this.unchosen,
    this.send,
    this.stop,
    this.uncheckedFile = false,
  });

  /// Whether the model takes a language from each read, so the control shows.
  final bool selectable;

  /// The list, in the order it is shown.
  final List<LanguageEntry> entries;

  /// The language the control shows: the one a read is made in, or the chosen
  /// one the model lacks ([stop]). Null on a model that takes no language.
  /// `auto` when the saved settings ask for no language.
  final String? shown;

  /// What [shown] would be with nothing chosen.
  final String? unchosen;

  /// `render.read_language` of a read, and `load.language` of an audiobook
  /// export, which has an engine of its own. Null leaves the key as it is: both
  /// are then made in the language of the saved settings, or in the model's.
  final String? send;

  /// Why a read or an audiobook export may not start, or null.
  final LanguageStop? stop;

  /// The file has the size of a release and has not been compared with it.
  final bool uncheckedFile;

  /// Whether [shown] is a Chinese the file does not name.
  bool get unsaidChinese => stop == null && shown == 'zh';

  /// The language to name on the folded model line: a chosen one, where it is
  /// not what the model reads with nothing chosen.
  String? get folded => shown == unchosen ? null : shown;

  /// The language to name on Render again: the one it renders in now, where the
  /// read it repeats was made in another, [replayed].
  String? renderAgainIn(String? replayed) =>
      replayed == null || shown == replayed || shown == 'auto' ? null : shown;
}

/// Asked first, whatever order a file lists them in.
const _first = ['yue', 'cmn', 'en'];

/// One row of the loaded model: [code] and [asks] name it to a person, from the
/// catalogue where the model is a release, and [send] is the engine's own code.
typedef _Row = ({String code, Set<String> asks, String send, bool isDefault});

/// The language a read is made in, on the model [capabilities] and [schema]
/// describe.
///
/// * [published] is the catalogue's statement of the selected release. It names
///   the rows, since a release opened by path does not yet know that its Chinese
///   is Cantonese. The code sent is always the loaded engine's own for the row.
/// * [newer] is that of the release that is an update of it, or null.
/// * [saved] is `load.language` in the saved settings, with which the model was
///   loaded.
/// * [choice] is the language the person chose, or null.
///
/// With nothing chosen a read is made in, in this order: the language [saved]
/// names; Cantonese, where the file declares it or the release is known to speak
/// it; the row a load with no language prompts with.
ReadLanguage readLanguageOf({
  required Map<String, Object?>? schema,
  required Map<String, Object?>? capabilities,
  ModelLanguages? published,
  ModelLanguages? newer,
  String? saved,
  String? choice,
}) {
  if (capabilities == null) return const ReadLanguage();
  final values = _valuesOf(schema, capabilities);
  if (values == null) {
    return ReadLanguage(
      stop: choice == null
          ? null
          : LanguageStop(LanguageStopKind.cannotTell, choice),
    );
  }
  return _resolveLanguage(
    stated: ModelLanguages.parse(capabilities),
    values: values,
    published: published,
    newer: newer,
    saved: saved,
    choice: choice,
  );
}

/// A resumed book may use a different release from the loaded reader. Its
/// catalogue already names the rows, so it needs no hints from the reader.
ReadLanguage _resolveLanguage({
  required ModelLanguages? stated,
  required String? saved,
  required String? choice,
  List<Object?> values = const [],
  ModelLanguages? published,
  ModelLanguages? newer,
}) {
  final own = stated ?? const ModelLanguages();
  final rows = _rowsOf(own, published, [
    for (final asked in [saved, choice])
      if (stated != null && values.contains(asked)) asked!,
  ]);
  _Row? rowFor(String asked) =>
      rows.where((row) => row.code == asked).firstOrNull ??
      rows.where((row) => row.asks.contains(asked)).firstOrNull;
  final byDefault = rows.where((row) => row.isDefault).firstOrNull;
  // What a read is made in with nothing chosen.
  final open = saved == null ? rowFor('yue') ?? byDefault : rowFor(saved);
  final unchosen = open?.code ?? saved;
  final entries = <LanguageEntry>[
    if (open == null && saved != null) (code: saved, clears: true),
    for (final row in _ordered(rows, open)) (code: row.code, clears: false),
  ];
  final unchecked = published == null && own.unchecked.contains('yue');

  final row = choice == null ? open : rowFor(choice);
  if (choice != null && row == null) {
    final why = _lacks(choice, rows, unchecked);
    return ReadLanguage(
      selectable: true,
      entries: entries,
      shown: choice,
      unchosen: unchosen,
      stop: LanguageStop(
        why,
        choice,
        inNewer:
            why == LanguageStopKind.missing &&
            (newer?.spoken.any((row) => row.askedAs.contains(choice)) ?? false),
      ),
      uncheckedFile: unchecked,
    );
  }
  // The load answers a read that names no language, so only another language
  // is sent. A choice is sent whenever the saved settings name one, whether or
  // not it is the same.
  final send = choice == null && saved != null
      ? null
      : saved == null && row == byDefault
      ? null
      : row?.send;
  return ReadLanguage(
    selectable: true,
    entries: entries,
    shown: row?.code ?? saved,
    unchosen: unchosen,
    send: send,
    uncheckedFile: unchecked,
  );
}

/// How an unfinished audiobook goes on: with `load.language` set to [send], or
/// left as the saved settings make it where that is null; or not, for [stop].
typedef ContinuedExport = ({String? send, LanguageStop? stop});

/// How an audiobook begun in [readIn], the language the person was shown, goes
/// on with the model [capabilities] and [schema] describe. [published] and
/// [saved] are those of [readLanguageOf]. When [resuming] a different release,
/// use its own languages instead of the reader's.
///
/// [started] is the `load.language` its export set, or null for none. It is
/// kept where it still means [readIn], since a chapter is rendered again when
/// its load changes. On another model, or with another saved language, the same
/// code, or none, can mean another language. The export then asks for [readIn]
/// by the code that means it now, or stops where the model does not have it or
/// does not say so.
///
/// With [readIn] null the language is not known: the export was begun before it
/// was recorded, or with a model that takes none. It goes on as its load has it.
ContinuedExport continuedExport({
  required Map<String, Object?>? schema,
  required Map<String, Object?>? capabilities,
  required ModelLanguages? published,
  required String? saved,
  required String? started,
  required String? readIn,
  ModelLanguages? resuming,
}) {
  if (readIn == null || (resuming == null && capabilities == null)) {
    return (send: started, stop: null);
  }
  ReadLanguage on(String? choice) => resuming != null
      ? _resolveLanguage(stated: resuming, saved: saved, choice: choice)
      : readLanguageOf(
          schema: schema,
          capabilities: capabilities,
          published: published,
          saved: saved,
          choice: choice,
        );
  final asBegun = on(started);
  if (asBegun.stop == null &&
      asBegun.shown == readIn &&
      (started != null || asBegun.send == null)) {
    return (send: started, stop: null);
  }
  if (readIn == 'auto') {
    return (send: asBegun.selectable ? 'auto' : null, stop: null);
  }
  final now = on(readIn);
  // A Chinese no file named is not known to be the one this model names.
  if (now.stop == null && now.shown == readIn) {
    return (send: now.send, stop: null);
  }
  // The export's load compares the file with the release it may be, as a read
  // does not, and then has the language or refuses it.
  final unchecked = (resuming ?? ModelLanguages.parse(capabilities))?.unchecked;
  if (unchecked != null && unchecked.contains(readIn)) {
    return (send: readIn, stop: null);
  }
  return (send: null, stop: LanguageStop(LanguageStopKind.startedIn, readIn));
}

/// The values a read can name a language by, or null where it can name none: on
/// a model that takes no language, and with a library that takes one only for a
/// load. Never decided from the engine's name.
List<Object?>? _valuesOf(
  Map<String, Object?>? schema,
  Map<String, Object?> capabilities,
) {
  final keys = capabilities['keys'];
  if (keys is! List || !keys.contains('language')) return null;
  Object? at = schema;
  for (final key in const [
    'properties',
    'render',
    'properties',
    'read_language',
  ]) {
    if (at is! Map) return null;
    at = at[key];
  }
  if (at is! Map) return null;
  final values = at['enum'];
  return values is List ? values : const [];
}

/// The rows of the loaded model: those its file declares, and those it answers
/// without declaring them. A file with no usable table still reads Chinese by
/// its built-in row, and one that does not declare a language of [asked] may
/// still answer it by that language's.
List<_Row> _rowsOf(
  ModelLanguages own,
  ModelLanguages? published,
  List<String> asked,
) {
  _Row named(ModelLanguage language) {
    final known = published?.spoken
        .where((release) => release.id == language.id)
        .firstOrNull;
    return (
      code: known?.code ?? language.code,
      asks: {...?known?.askedAs, ...language.askedAs},
      send: language.code,
      isDefault: language.isDefault,
    );
  }

  final rows = own.spoken.map(named).toList();
  bool answered(String code) =>
      code != 'auto' &&
      !own.missing.contains(code) &&
      !own.unchecked.contains(code) &&
      !rows.any((row) => row.code == code || row.asks.contains(code));
  if (!rows.any((row) => row.isDefault || row.asks.contains('yue')) &&
      answered('zh')) {
    rows.insert(0, (
      code: 'zh',
      asks: const {'zh'},
      send: 'zh',
      isDefault: true,
    ));
  }
  for (final code in asked) {
    if (answered(code)) {
      rows.add((code: code, asks: {code}, send: code, isDefault: false));
    }
  }
  return rows;
}

/// [first], then Cantonese, Mandarin and English, then the file's own order.
List<_Row> _ordered(List<_Row> rows, _Row? first) => [
  ?first,
  for (final code in _first)
    ...rows.where((row) => row != first && row.code == code),
  ...rows.where((row) => row != first && !_first.contains(row.code)),
];

/// Why a model has no row for [choice]. Where it has a Chinese that nothing
/// names, it is not said to lack Cantonese or Mandarin, even with the other of
/// the two on a row of its own.
LanguageStopKind _lacks(String choice, List<_Row> rows, bool unchecked) {
  final unnamed = rows.any((row) => row.code == 'zh');
  if (!const {'yue', 'cmn'}.contains(choice) || !unnamed) {
    return LanguageStopKind.missing;
  }
  return unchecked ? LanguageStopKind.unchecked : LanguageStopKind.unsaid;
}

/// `load.language` in the saved engine [settings], or null when they name none.
String? savedLoadLanguage(Map<String, Object?> settings) {
  final load = settings['load'];
  final language = load is Map ? load['language'] : null;
  return language is String && language.isNotEmpty ? language : null;
}

/// The key of `reader-ui.json` that holds the chosen language. It is not kept
/// in the engine's settings: a load copies those, so a change would reload the
/// model and reach the voice Android's own text-to-speech uses.
const readLanguagePreference = 'read_language';

/// The stored choice, or null when nothing usable is stored. A language this
/// version does not know is kept: the model is asked for it by name, and a read
/// it cannot make is refused, not made in another language.
String? storedReadLanguage(Object? value) =>
    value is String &&
        RegExp(r'^[a-z]{2,3}(-[A-Za-z0-9]{1,8})*$').hasMatch(value)
    ? value
    : null;

/// The key of a read's saved options that names the language it was made in, as
/// it was shown to the person. It is not the code the read sent.
const readLanguageOption = 'read_language';

/// The language a read's saved [options] name, or null: none is named by a read
/// made before this was recorded, nor by one from a model that takes none.
String? recordedReadLanguage(Map<String, Object?> options) {
  final value = options[readLanguageOption];
  return value == 'auto' ? 'auto' : storedReadLanguage(value);
}

/// What Roll reads to let a person hear a new voice, or null for no preview: a
/// sentence in the chosen language. [unchosen], the reader's own sentence, is
/// read with nothing chosen ([choice] null), on a model that takes no language
/// and for a Chinese the file does not name.
String? previewSentence(
  ReadLanguage language, {
  required String? choice,
  required String unchosen,
}) {
  if (choice == null || language.stop != null || language.shown == 'zh') {
    return unchosen;
  }
  return const {
    'yue': '你啱啱換嘅聲，聽落就係咁。',
    'cmn': '你剛換的聲音，聽起來就是這樣。',
    'en': 'This is how the voice you rolled sounds.',
  }[language.shown];
}
