import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:widgetbook/widgetbook.dart';

import 'books_preview.dart';
import 'phone_preview.dart';
import 'reader_preview.dart';
import 'cloning_preview.dart';
import 'preview_files.dart';

void main() {
  usePreviewFiles();
  runApp(const ReaderCatalog());
}

class ReaderCatalog extends StatelessWidget {
  const ReaderCatalog({super.key});

  @override
  Widget build(BuildContext context) {
    return Widgetbook.material(
      directories: [
        WidgetbookFolder(
          name: 'Journeys',
          children: [
            WidgetbookComponent(
              name: booksComponent,
              useCases: [
                for (final scenario in BooksScenario.values)
                  WidgetbookUseCase(
                    name: scenario.title,
                    builder: (_) => BooksPreview(
                      key: ValueKey(scenario),
                      scenario: scenario,
                    ),
                  ),
              ],
            ),
            WidgetbookComponent(
              name: cloningComponent,
              useCases: [
                for (final scenario in CloningScenario.values)
                  WidgetbookUseCase(
                    name: scenario.title,
                    builder: (_) => CloningPreview(
                      key: ValueKey(scenario),
                      scenario: scenario,
                    ),
                  ),
              ],
            ),
            WidgetbookComponent(
              name: phoneComponent,
              useCases: [
                for (final scenario in PhoneScenario.values)
                  WidgetbookUseCase(
                    name: scenario.title,
                    builder: (_) => PhonePreview(
                      key: ValueKey(scenario),
                      scenario: scenario,
                    ),
                  ),
              ],
            ),
            WidgetbookComponent(
              name: readerComponent,
              useCases: [
                for (final scenario in ReaderScenario.values)
                  WidgetbookUseCase(
                    name: scenario.title,
                    builder: (_) => ReaderPreview(
                      key: ValueKey(scenario),
                      scenario: scenario,
                    ),
                  ),
              ],
            ),
          ],
        ),
      ],
      addons: [
        LocalizationAddon(
          locales: const [
            Locale('en'),
            Locale.fromSubtags(
              languageCode: 'zh',
              scriptCode: 'Hant',
              countryCode: 'HK',
            ),
          ],
          localizationsDelegates: [
            AppLocalizations.delegate,
            ...GlobalMaterialLocalizations.delegates,
          ],
        ),
        ThemeAddon<ThemeData>(
          themeBuilder: (_, theme, child) => Theme(data: theme, child: child),
          themes: [
            for (final brightness in Brightness.values)
              WidgetbookTheme(
                name: brightness == Brightness.light ? 'Light' : 'Dark',
                data: ThemeData(
                  colorSchemeSeed: Colors.teal,
                  brightness: brightness,
                  useMaterial3: true,
                ),
              ),
          ],
        ),
      ],
    );
  }
}
