import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'l10n/app_localizations.dart';
import 'read_language.dart';

extension LanguageStopText on LanguageStop {
  /// The stop in the display language, with what to do about it.
  String text(AppLocalizations strings) => switch (kind) {
    LanguageStopKind.missing =>
      inNewer
          ? strings.readerLanguageInNewer(strings.readerLanguageName(code))
          : strings.readerLanguageMissing(strings.readerLanguageName(code)),
    LanguageStopKind.unsaid => strings.readerLanguageUnsaidStop,
    LanguageStopKind.unchecked => strings.readerLanguageUnchecked,
    LanguageStopKind.cannotTell => strings.readerLanguageCannotTell(
      strings.readerLanguageName(code),
    ),
    LanguageStopKind.startedIn => strings.readerExportStartedIn(
      strings.readerLanguageName(code),
    ),
  };
}

/// The language a read was made in, [code], above its player.
class ReadInLanguage extends StatelessWidget {
  const ReadInLanguage(this.code, {super.key = const Key('read_in_language')});

  final String code;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final name = strings.readerLanguageName(code);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 12),
      child: Text(
        code == 'auto' ? name : strings.readerReadIn(name),
        style: Theme.of(context).textTheme.bodySmall,
      ),
    );
  }
}

void _choose(
  ReadLanguage language,
  String? code,
  ValueChanged<String?> onChoose,
) {
  final entry = language.entries
      .where((entry) => entry.code == code)
      .firstOrNull;
  if (entry != null) onChoose(entry.clears ? null : code);
}

/// The reading language beside Speak, as its short code, such as YUE. It opens
/// the same list as [ReaderLanguagePicker] (#1493).
class ReaderLanguageCode extends StatelessWidget {
  const ReaderLanguageCode({
    super.key = const Key('read_language_code'),
    required this.language,
    required this.enabled,
    required this.onChoose,
  });

  final ReadLanguage language;
  final bool enabled;

  /// The chosen language, or null for none.
  final ValueChanged<String?> onChoose;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final colors = Theme.of(context).colorScheme;
    final shown = language.shown!;
    final label = strings.readerLanguageShown(
      strings.readerLanguageName(shown),
    );
    final color = !enabled
        ? Theme.of(context).disabledColor
        : language.stop == null
        ? colors.primary
        : colors.error;
    return PopupMenuButton<String>(
      tooltip: label,
      enabled: enabled,
      initialValue: shown,
      onSelected: (code) => _choose(language, code, onChoose),
      itemBuilder: (context) => [
        for (final entry in language.entries)
          CheckedPopupMenuItem(
            key: Key('language_code_${entry.code}'),
            value: entry.code,
            checked: entry.code == shown,
            child: Text(strings.readerLanguageName(entry.code)),
          ),
      ],
      child: Semantics(
        button: true,
        enabled: enabled,
        label: label,
        excludeSemantics: true,
        child: ConstrainedBox(
          // As tall as Speak and Render beside it.
          constraints: const BoxConstraints(minWidth: 56, minHeight: 48),
          child: DecoratedBox(
            decoration: BoxDecoration(
              border: Border.all(color: color),
              borderRadius: BorderRadius.circular(24),
            ),
            child: Center(
              widthFactor: 1,
              heightFactor: 1,
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 12),
                child: Text(
                  shown.toUpperCase(),
                  style: Theme.of(context).textTheme.labelLarge
                      ?.copyWith(color: color),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The reading language of the loaded model (#1391): its list, and under the
/// control what the person should know about the language it shows.
class ReaderLanguagePicker extends StatelessWidget {
  const ReaderLanguagePicker({
    super.key,
    required this.language,
    required this.enabled,
    required this.onChoose,
  });

  final ReadLanguage language;
  final bool enabled;

  /// The chosen language, or null for none.
  final ValueChanged<String?> onChoose;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final colors = Theme.of(context).colorScheme;
    final type = Theme.of(context).textTheme;
    final shown = language.shown;
    final listed = language.entries.any((entry) => entry.code == shown);
    final stop = language.stop;
    final line = stop != null
        ? stop.text(strings)
        : !language.unsaidChinese
        ? null
        : language.uncheckedFile
        ? strings.readerLanguageUnchecked
        : strings.readerLanguageUnsaid;
    return Column(
      key: const Key('read_language'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        DropdownButtonFormField<String>(
          // A new list or choice is a new field: the field keeps its own value.
          key: ValueKey((
            shown,
            language.entries.map((entry) => entry.code).join(' '),
          )),
          initialValue: listed ? shown : null,
          // A chosen language the model lacks is shown and is not in its list.
          hint: shown == null
              ? null
              : Text(
                  strings.readerLanguageName(shown),
                  style: type.titleMedium?.copyWith(color: colors.onSurface),
                ),
          isExpanded: true,
          itemHeight: null,
          decoration: InputDecoration(
            labelText: strings.readerReadingLanguage,
            labelStyle: TextStyle(color: colors.onSurfaceVariant),
            floatingLabelBehavior: FloatingLabelBehavior.always,
            filled: true,
            fillColor: colors.surface,
            border: const OutlineInputBorder(),
            isDense: true,
          ),
          items: [
            for (final entry in language.entries)
              DropdownMenuItem(
                key: Key('reading_language_${entry.code}'),
                value: entry.code,
                child: Text(strings.readerLanguageName(entry.code)),
              ),
            // Under the list, and not a choice.
            DropdownMenuItem(
              key: const Key('reading_languages_listed'),
              enabled: false,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  const Divider(height: 12),
                  Padding(
                    padding: const EdgeInsets.symmetric(vertical: 6),
                    child: Text(
                      strings.readerLanguagesListed,
                      style: type.bodySmall?.copyWith(
                        color: colors.onSurfaceVariant,
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ],
          selectedItemBuilder: (context) => [
            for (final entry in language.entries)
              Align(
                alignment: AlignmentDirectional.centerStart,
                child: Text(strings.readerLanguageName(entry.code)),
              ),
            const SizedBox.shrink(),
          ],
          onChanged: enabled
              ? (code) {
                  _choose(language, code, onChoose);
                }
              : null,
        ),
        if (line != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(12, 6, 12, 4),
            child: Text(
              line,
              key: Key(stop == null ? 'language_note' : 'language_stop'),
              style: type.bodySmall?.copyWith(
                color: stop == null ? colors.onSurfaceVariant : colors.error,
              ),
            ),
          ),
      ],
    );
  }
}

/// Read anyway and Cancel, under a stop the person may pass.
class LanguageStopActions extends StatelessWidget {
  const LanguageStopActions({
    super.key,
    required this.onReadAnyway,
    required this.onCancel,
  });

  final VoidCallback onReadAnyway, onCancel;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    return Wrap(
      spacing: 8,
      children: [
        FilledButton.tonal(
          key: const Key('language_read_anyway'),
          onPressed: onReadAnyway,
          child: Text(strings.readerReadAnyway),
        ),
        TextButton(
          key: const Key('language_cancel'),
          onPressed: onCancel,
          child: Text(strings.readerCancel),
        ),
      ],
    );
  }
}

/// The model panel's summary with the voice, and with the reading [language]
/// where the model takes one: under the voice in a narrow panel, beside it in a
/// wide one.
class ModelControls extends StatelessWidget {
  const ModelControls({
    super.key,
    required this.summary,
    required this.voice,
    this.language,
  });

  final Widget summary, voice;
  final Widget? language;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final wide =
          constraints.maxWidth / MediaQuery.textScalerOf(context).scale(1) >=
          650;
      final language = this.language;
      if (wide && language == null) {
        return Row(
          children: [
            Expanded(child: summary),
            const SizedBox(width: 16),
            SizedBox(width: 220, child: voice),
          ],
        );
      }
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          summary,
          const SizedBox(height: 16),
          if (wide)
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(child: voice),
                const SizedBox(width: 16),
                Expanded(child: language!),
              ],
            )
          else ...[
            voice,
            if (language != null) ...[const SizedBox(height: 16), language],
          ],
        ],
      );
    },
  );
}

/// The folded model line: the model's [title] and [state], cut to fit, and a
/// chosen [language], which never is. A narrow line puts it under the title.
class FoldedModelText extends StatelessWidget {
  const FoldedModelText({
    super.key,
    required this.title,
    required this.state,
    this.language,
  });

  final Widget title, state;
  final String? language;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final type = Theme.of(context).textTheme;
      final dot = Text(' · ', style: type.bodyMedium);
      final name = language == null
          ? null
          : Text(
              appStrings(context).readerLanguageName(language!),
              key: const Key('folded_language'),
              style: type.titleSmall,
            );
      final inline =
          constraints.maxWidth / MediaQuery.textScalerOf(context).scale(1) >=
          420;
      final line = Row(
        children: [
          Flexible(flex: 2, child: title),
          dot,
          if (name != null && inline) ...[name, dot],
          Flexible(child: state),
        ],
      );
      if (name == null || inline) return line;
      return Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [line, name],
      );
    },
  );
}
