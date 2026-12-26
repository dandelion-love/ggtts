/// Statements a library makes about a model's languages (#1391), in the form
/// `crates/ggtts-core/src/languages.rs` writes them.
library;

/// The values of `render.read_language`.
const languageValues = [
  'auto', 'en', 'ru', 'zh', 'ja', 'ko', 'de', //
  'fr', 'es', 'it', 'pt', 'yue', 'cmn',
];

/// The options schema of a library that takes a language for each read.
final readLanguageSchema = optionsSchema(['read_language', 'max_read_s']);

/// The options schema of a library that lists [render] options.
Map<String, Object?> optionsSchema(List<String> render) => {
  'properties': {
    'load': {
      'properties': {
        'language': <String, Object?>{},
        'speaker': <String, Object?>{},
      },
    },
    'render': {
      'properties': {
        for (final key in render)
          key: <String, Object?>{
            if (key == 'read_language') 'enum': languageValues,
          },
      },
    },
  },
};

Map<String, Object?> _row(
  String code,
  int id,
  String name, {
  List<String>? askedAs,
  bool isDefault = false,
}) => {
  'code': code,
  'id': id,
  'names': [name],
  'asked_as': askedAs ?? [code],
  'default': isDefault,
};

List<Object?> _none(List<String> codes) => [
  for (final code in codes) {'code': code, 'why': 'not in this file: $code'},
];

/// The rows every Qwen3-TTS release declares beside its Chinese one.
final _others = [
  _row('en', 2050, 'english'),
  _row('de', 2053, 'german'),
  _row('it', 2070, 'italian'),
  _row('pt', 2071, 'portuguese'),
  _row('es', 2054, 'spanish'),
  _row('ja', 2058, 'japanese'),
  _row('ko', 2064, 'korean'),
  _row('fr', 2061, 'french'),
  _row('ru', 2069, 'russian'),
];

/// The released Hong Kong Cantonese models, whose Chinese row is Cantonese.
final released = <String, Object?>{
  'languages': [
    _row('yue', 2055, 'chinese', askedAs: ['yue', 'zh'], isDefault: true),
    ..._others,
  ],
  'languages_missing': _none(['cmn']),
  'languages_unchecked': _none([]),
  'languages_defect': null,
};

/// The 1.7B from v0.0.6 on, which has a row for Mandarin as well.
final releasedWithMandarin = <String, Object?>{
  'languages': [
    ...released['languages'] as List,
    _row('cmn', 2087, 'mandarin'),
  ],
  'languages_missing': _none([]),
  'languages_unchecked': _none([]),
  'languages_defect': null,
};

/// The same file, before the engine has compared it with the release.
final releasedUnchecked = <String, Object?>{
  'languages': [_row('zh', 2055, 'chinese', isDefault: true), ..._others],
  'languages_missing': _none(['cmn']),
  'languages_unchecked': _none(['yue']),
  'languages_defect': null,
};

/// The 1.7B from v0.0.6 on, before the engine has compared it.
final withMandarinUnchecked = <String, Object?>{
  'languages': [
    ...releasedUnchecked['languages'] as List,
    _row('cmn', 2087, 'mandarin'),
  ],
  'languages_missing': _none([]),
  'languages_unchecked': _none(['yue']),
  'languages_defect': null,
};

/// A file of someone's own with the same names.
final ownFile = <String, Object?>{
  'languages': [_row('zh', 2055, 'chinese', isDefault: true), ..._others],
  'languages_missing': _none(['yue', 'cmn']),
  'languages_unchecked': _none([]),
  'languages_defect': null,
};

/// A file with a row for Chinese and one each for Cantonese and Mandarin.
final threeChinese = <String, Object?>{
  'languages': [
    _row('zh', 0, 'chinese', isDefault: true),
    _row('en', 1, 'english'),
    _row('cmn', 11, 'mandarin'),
    _row('yue', 10, 'cantonese'),
  ],
  'languages_missing': _none(['ja', 'ko', 'de', 'fr', 'ru', 'pt', 'es', 'it']),
  'languages_unchecked': _none([]),
  'languages_defect': null,
};

/// A file with a Chinese row it does not name, and Cantonese on another.
final besideCantonese = <String, Object?>{
  'languages': [
    _row('zh', 2055, 'chinese', isDefault: true),
    _row('en', 2050, 'english'),
    _row('yue', 2087, 'cantonese'),
  ],
  'languages_missing': _none(['cmn']),
  'languages_unchecked': _none([]),
  'languages_defect': null,
};

/// The same with Mandarin on the other.
final besideMandarin = <String, Object?>{
  'languages': [
    _row('zh', 2055, 'chinese', isDefault: true),
    _row('en', 2050, 'english'),
    _row('cmn', 2074, 'mandarin'),
  ],
  'languages_missing': _none(['yue']),
  'languages_unchecked': _none([]),
  'languages_defect': null,
};

/// And with the size of a release it has not been compared with.
final besideMandarinUnchecked = <String, Object?>{
  ...besideMandarin,
  'languages_missing': _none([]),
  'languages_unchecked': _none(['yue']),
};

/// A file whose Chinese row is Cantonese, with Mandarin on its own.
final withMandarin = <String, Object?>{
  'languages': [
    _row('yue', 2055, 'cantonese', askedAs: ['yue', 'zh'], isDefault: true),
    _row('en', 2050, 'english'),
    _row('cmn', 2074, 'mandarin'),
  ],
  'languages_missing': _none(['ja', 'ko', 'de', 'fr', 'ru', 'pt', 'es', 'it']),
  'languages_unchecked': _none([]),
  'languages_defect': null,
};

/// A file with no language table: its built-in rows still answer.
final noTable = <String, Object?>{
  'languages': <Object?>[],
  'languages_missing': _none(['yue', 'cmn']),
  'languages_unchecked': _none([]),
  'languages_defect': null,
};

/// The capability statement of an engine that takes a language, on a model that
/// states [languages].
Map<String, Object?> speaking(Map<String, Object?> languages) => {
  'family': 'qwen3-tts',
  'cancellable': true,
  'keys': ['sampler.tokens', 'language'],
  ...languages,
};

/// The capability statement of an engine that takes no language.
final speaksOne = <String, Object?>{
  'family': 'kitten-tts',
  'cancellable': true,
  'keys': ['threadpool'],
  'languages': <Object?>[],
  'languages_missing': <Object?>[],
  'languages_unchecked': <Object?>[],
  'languages_defect': null,
};
