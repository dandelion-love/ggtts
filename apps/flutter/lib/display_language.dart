import 'package:flutter/widgets.dart';

import 'reader_ui_preferences.dart';

enum DisplayLanguage {
  english('en', Locale('en')),
  hongKong(
    'zh-Hant-HK',
    Locale.fromSubtags(
      languageCode: 'zh',
      scriptCode: 'Hant',
      countryCode: 'HK',
    ),
  );

  const DisplayLanguage(this.tag, this.locale);

  final String tag;
  final Locale locale;

  static DisplayLanguage fromStored(Object? tag) =>
      values.where((language) => language.tag == tag).firstOrNull ?? english;
}

class DisplayLanguageScope extends InheritedWidget {
  const DisplayLanguageScope({
    super.key,
    required this.selected,
    required this.ready,
    required this.save,
    this.ui,
    required super.child,
  });

  final DisplayLanguage selected;
  final bool ready;
  final Future<void> Function(DisplayLanguage) save;

  /// The reader's UI preferences document, shared by every page of the app.
  final ReaderUiPreferences? ui;

  static DisplayLanguageScope? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<DisplayLanguageScope>();

  @override
  bool updateShouldNotify(DisplayLanguageScope oldWidget) =>
      selected != oldWidget.selected || ready != oldWidget.ready;
}
