import 'model_catalog.dart';

/// A name that has moved to a newer release, on a device with the older one's
/// files (#1428).
///
/// The app never swaps the files under a name by itself. Until the person takes
/// the update, the older release stands in for the newer: it is loaded, shown and
/// exported with, and what the person stored keeps the name they chose.
///
/// [newer] and [older] are the names of the two releases in the catalogue.
typedef ReleaseStandIn = ({String newer, String older});

/// Where the reader keeps which older release stands in for which newer one.
/// A record rather than a look at the files: with both installed, the person
/// goes on with the one they had.
const keptReleasesPreference = 'kept_releases';

/// The stored record: the older release's name by the newer one's. Anything
/// unreadable is left out, so the files that are there decide.
Map<String, String> storedReleases(Object? value) => value is Map
    ? Map.unmodifiable({
        for (final MapEntry(:key, :value) in value.entries)
          if (key is String && value is String) key: value,
      })
    : const {};

/// [settings] with the release or files [model] to load, and nothing else
/// changed.
Map<String, Object?> withModel(Map<String, Object?> settings, String model) => {
  ...settings,
  'load': {
    ...?settings['load'] as Map<Object?, Object?>?,
    'model': model,
  }.cast<String, Object?>(),
};

/// The codes of the languages [newer] speaks and [older] does not, in the
/// catalogue's order.
List<String> addedLanguages(PublishedModel newer, PublishedModel older) {
  final before = {...?older.languages?.spoken.map((row) => row.code)};
  return [
    if (older.languages != null)
      for (final row in newer.languages?.spoken ?? const [])
        if (!before.contains(row.code)) row.code,
  ];
}
