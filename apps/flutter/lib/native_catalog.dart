import 'dart:isolate';

import 'ggtts.dart';

/// The model catalog of the speech engine's library.
Future<Map<String, Object?>> nativeModelCatalog() =>
    Isolate.run(() => Ggtts(openGgtts()).modelCatalog());
