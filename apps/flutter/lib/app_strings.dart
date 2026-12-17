import 'package:flutter/widgets.dart';

import 'l10n/app_localizations.dart';
import 'l10n/app_localizations_en.dart';

final _englishStrings = AppLocalizationsEn();

AppLocalizations appStrings(BuildContext context) =>
    Localizations.of<AppLocalizations>(context, AppLocalizations) ??
    _englishStrings;
