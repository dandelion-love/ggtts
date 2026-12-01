import 'dart:async';

import 'resident_model.dart';

/// Release independent per-read audio and model resources, retaining both errors.
Future<void> closeReadResources({
  required FutureOr<void> Function() closeAudio,
  required FutureOr<void> Function() closeModel,
}) async {
  Object? first;
  StackTrace? firstStack;
  try {
    await closeAudio();
  } catch (error, stack) {
    first = error;
    firstStack = stack;
  }
  try {
    await closeModel();
  } catch (error, stack) {
    if (first != null) {
      throw ResidentCleanupFailure(first, firstStack!, error, stack);
    }
    rethrow;
  }
  if (first != null) Error.throwWithStackTrace(first, firstStack!);
}
